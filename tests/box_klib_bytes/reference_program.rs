//! What `box()` answers when the exact platform kotlinc links and runs a case.
//!
//! The program is linked from the reference KLIBs the byte score already compiles (see
//! [`super::reference`]), so the case's module graph, fragments, friends, directive libraries and
//! compiler configuration are the ones its library references were built with. A generated runner
//! module calls the final module's `box()` and prints the answer after
//! [`krusty::backend::BOX_RESULT_FRAME`]; Native links it into a `kexe`, Wasm into the program
//! Node.js runs. The answer is cached by the reference KLIBs' content and the link settings, so a
//! warm row replays it without starting a compiler.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::conformance::{ModuleUnit, TestTarget};

use super::super::common::byte_dump;
use super::reference::{self, Toolchain};
use super::Scratch;

/// What the reference toolchain made of a case's program.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReferenceAnswer {
    /// The program built and `box()` returned this.
    Returned(String),
    /// The reference compiler rejected a module or the runner, with its report.
    Rejected(String),
    /// The reference compiler died building a module or the program (a crash, not a diagnostic),
    /// with its report.
    Crashed(String),
}

/// How the reference compiler failed to build a program.
enum CompilerFailure {
    Rejected(String),
    Crashed(String),
}

/// Bumped whenever how the program is linked or its answer is stored changes.
const PROGRAM_FORMAT: &str = "klib-reference-program-v3";

/// Link and run the platform kotlinc's program for `source`, prepared exactly as the byte score
/// prepares it for `target`.
pub(crate) fn answer(
    target: TestTarget,
    file: &Path,
    source: &str,
) -> Result<ReferenceAnswer, String> {
    let (source, units) = super::reference_input(target, file, source)?;
    let (entries, _) = match reference::compile(target, &source, &units) {
        Ok(compiled) => compiled,
        Err(error) if error.starts_with("reference rejected module ") => {
            return Ok(ReferenceAnswer::Rejected(error));
        }
        Err(error) => return Err(error),
    };
    let toolchain = reference::toolchain(target)?;
    let units = reference::reference_units(&source, &units, target)?;
    let mut modules: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for ((module, entry), bytes) in entries {
        modules.entry(module).or_default().insert(entry, bytes);
    }
    let settings = link_settings(target, &source)?;
    // The link order rides the key by module name, so a change in how libraries are ordered never
    // replays an answer linked in another order.
    let names = units
        .iter()
        .map(|unit| (unit.name.clone(), PathBuf::from(&unit.name)))
        .collect::<BTreeMap<_, _>>();
    let link_order = program_libraries(&units, &names)?;
    let fingerprint = fingerprint(target, &toolchain, &link_order, &modules, &settings);
    let path = super::reference_cache::path(fingerprint);
    let cacheable = byte_dump::published_compiler_id().is_some();
    if let Some(files) = cacheable
        .then(|| super::reference_cache::load(&path, fingerprint))
        .flatten()
    {
        return decode(&files);
    }
    let files = live(target, &toolchain, &units, &modules, &settings)?;
    // A crash may be the machine's (memory, a killed process) as much as the program's, so it is
    // never replayed from the cache.
    if cacheable && !files.contains_key("crashed") {
        super::reference_cache::store(&path, fingerprint, &files)?;
    }
    decode(&files)
}

/// The case-wide arguments every reference compilation of the case receives, plus the backend
/// options a Wasm program is linked with.
struct LinkSettings {
    arguments: Vec<String>,
    language_version: Option<String>,
    api_version: Option<String>,
    link_arguments: Vec<String>,
    directive_libraries: Vec<PathBuf>,
}

fn link_settings(target: TestTarget, source: &str) -> Result<LinkSettings, String> {
    let configuration = krusty::conformance::platform_compiler_configuration(source, target)?;
    let link_arguments = match target {
        TestTarget::WasmJs | TestTarget::WasmWasi => {
            krusty::conformance::WasmCompilerOptions::from_source(source)?
                .reference_arguments(target.compilation_target())
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect()
        }
        TestTarget::Native | TestTarget::Jvm => Vec::new(),
    };
    Ok(LinkSettings {
        arguments: configuration.arguments,
        language_version: configuration
            .language_version
            .map(|version| version.to_string()),
        api_version: configuration.api_version.map(|version| version.to_string()),
        link_arguments,
        directive_libraries: krusty::toolchain::klib_libraries_for(
            source,
            target.compilation_target(),
        )?,
    })
}

fn fingerprint(
    target: TestTarget,
    toolchain: &Toolchain,
    link_order: &(PathBuf, Vec<PathBuf>),
    modules: &BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    settings: &LinkSettings,
) -> u128 {
    let mut blob = Vec::new();
    let mut field = |bytes: &[u8]| {
        blob.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        blob.extend_from_slice(bytes);
    };
    field(PROGRAM_FORMAT.as_bytes());
    field(super::super::kotlin_native_multimodule_support::box_runner_source("box").as_bytes());
    field(format!("{target:?}").as_bytes());
    field(std::env::consts::ARCH.as_bytes());
    field(toolchain.identity.as_bytes());
    field(format!("{link_order:?}").as_bytes());
    for (module, entries) in modules {
        field(module.as_bytes());
        for (entry, bytes) in entries {
            field(entry.as_bytes());
            field(bytes);
        }
    }
    field(format!("{:?}", settings.arguments).as_bytes());
    field(format!("{:?}", settings.link_arguments).as_bytes());
    for library in &settings.directive_libraries {
        field(library.to_string_lossy().as_bytes());
    }
    byte_dump::fingerprint_parts(&[&blob])
}

fn decode(files: &BTreeMap<String, Vec<u8>>) -> Result<ReferenceAnswer, String> {
    let text = |bytes: &Vec<u8>| String::from_utf8(bytes.clone()).map_err(|e| e.to_string());
    if let Some(reason) = files.get("rejected") {
        return Ok(ReferenceAnswer::Rejected(text(reason)?));
    }
    if let Some(reason) = files.get("crashed") {
        return Ok(ReferenceAnswer::Crashed(text(reason)?));
    }
    let stdout = text(
        files
            .get("stdout")
            .ok_or("a reference answer holds no stdout")?,
    )?;
    let (_, answer) = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .ok_or_else(|| format!("the reference program printed no box frame:\n{stdout}"))?;
    if answer.contains(krusty::backend::BOX_RESULT_FRAME) {
        return Err("the reference program printed more than one box frame".into());
    }
    Ok(ReferenceAnswer::Returned(answer.to_owned()))
}

/// The final module's KLIB, and the libraries the runner links: its dependency closure in the
/// plan's dependency-first order. Linking module KLIBs is what a Gradle build does, so a friend is
/// not reordered: among equal internal signatures the linker picks the same declaration whatever
/// the library order.
fn program_libraries(
    units: &[ModuleUnit],
    built: &BTreeMap<String, PathBuf>,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let final_unit = units.last().ok_or("a reference program has no module")?;
    let path = |name: &str| {
        built
            .get(name)
            .cloned()
            .ok_or_else(|| format!("reference module {name} has no KLIB"))
    };
    let mut closure: Vec<String> = Vec::new();
    let mut pending: Vec<&str> = final_unit.deps.iter().map(String::as_str).collect();
    while let Some(name) = pending.pop() {
        if closure.iter().any(|seen| seen == name) {
            continue;
        }
        closure.push(name.to_owned());
        let unit = units
            .iter()
            .find(|unit| unit.name == name)
            .ok_or_else(|| format!("reference module dependency {name} is not planned"))?;
        pending.extend(unit.deps.iter().map(String::as_str));
    }
    // Keep the plan's dependency-first order rather than discovery order.
    let libraries = units
        .iter()
        .filter(|unit| closure.contains(&unit.name))
        .map(|unit| path(&unit.name))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((path(&final_unit.name)?, libraries))
}

fn live(
    target: TestTarget,
    toolchain: &Toolchain,
    units: &[ModuleUnit],
    modules: &BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    settings: &LinkSettings,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let scratch = Scratch::new()?;
    let mut built = BTreeMap::new();
    for (ordinal, (module, entries)) in modules.iter().enumerate() {
        let root = scratch.0.join(format!("klib-{ordinal}"));
        for (entry, bytes) in entries {
            let path = root.join(entry);
            std::fs::create_dir_all(path.parent().ok_or("a KLIB entry has no parent")?)
                .map_err(|e| e.to_string())?;
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        built.insert(module.clone(), root);
    }
    let final_unit = units.last().ok_or("a reference program has no module")?;
    let call =
        super::super::kotlin_native_multimodule_support::box_call_in_final_unit(&final_unit.files)
            .map_err(str::to_owned)?;
    let runner = scratch.0.join("runner/KrustyBoxRunner.kt");
    std::fs::create_dir_all(runner.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(
        &runner,
        super::super::kotlin_native_multimodule_support::box_runner_source(&call),
    )
    .map_err(|e| e.to_string())?;
    let (main, mut libraries) = program_libraries(units, &built)?;
    for library in &settings.directive_libraries {
        if !libraries.contains(library) {
            libraries.push(library.clone());
        }
    }
    let run = match target {
        TestTarget::Native => {
            libraries.insert(0, main);
            native_program(&scratch.0, &runner, &libraries, settings)?
        }
        TestTarget::WasmJs | TestTarget::WasmWasi => {
            libraries.insert(0, main);
            wasm_program(target, toolchain, &scratch.0, &runner, &libraries, settings)?
        }
        TestTarget::Jvm => return Err("the JVM oracle is not a KLIB program".into()),
    };
    Ok(match run {
        Err(CompilerFailure::Rejected(report)) => {
            BTreeMap::from([("rejected".to_owned(), report.into_bytes())])
        }
        Err(CompilerFailure::Crashed(report)) => {
            BTreeMap::from([("crashed".to_owned(), report.into_bytes())])
        }
        Ok(stdout) => BTreeMap::from([("stdout".to_owned(), stdout)]),
    })
}

/// A reference compiler's own rejection and its crash are both answers, kept apart; a refused
/// launch is not one.
fn compiler_failure(status: i32, step: &str, stderr: &str) -> CompilerFailure {
    if status == 1 && !super::super::common::reference_error_blocks_from(stderr).is_empty() {
        return CompilerFailure::Rejected(format!("reference rejected the {step}:\n{stderr}"));
    }
    CompilerFailure::Crashed(format!(
        "reference {step} failed (status {status}):\n{stderr}"
    ))
}

fn native_program(
    work: &Path,
    runner: &Path,
    libraries: &[PathBuf],
    settings: &LinkSettings,
) -> Result<Result<Vec<u8>, CompilerFailure>, String> {
    let root = super::super::reference_recording_support::kotlin_native_root()
        .ok_or("no exact Native distribution")?;
    let mut arguments: Vec<OsString> = vec![
        // ExtTestCaseGroupProvider supplies these opt-ins to every Native compilation.
        "-opt-in=kotlin.native.internal.InternalForKotlinNative".into(),
        "-opt-in=kotlin.native.internal.InternalForKotlinNativeTests".into(),
        "-target".into(),
        super::native_target()?
            .konan_name()
            .ok_or("unsupported Konan target")?
            .into(),
    ];
    arguments
        .extend(super::super::reference_recording_support::kotlin_native_program_arguments(&root));
    arguments.extend(["-produce", "program", "-output"].map(OsString::from));
    arguments.push(work.join("program").into());
    for library in libraries {
        arguments.push("-library".into());
        arguments.push(library.into());
    }
    arguments.extend(settings.arguments.iter().map(OsString::from));
    arguments.extend(
        krusty::conformance::reference_jvm_properties(
            settings.arguments.iter().map(String::as_str),
        )
        .into_iter()
        .map(OsString::from),
    );
    arguments.push(runner.into());
    let compile = super::super::common::kotlin_native_server::kotlinc_native(&root, &arguments);
    if compile.status != 0 {
        return Ok(Err(compiler_failure(
            compile.status,
            "Native program",
            &compile.stderr,
        )));
    }
    let run = super::super::reference_recording_support::run_program_bounded(Command::new(
        work.join("program.kexe"),
    ));
    if !run.status.success() {
        return Err(format!(
            "the kotlinc-native program exited with {}:\n{}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    Ok(Ok(run.stdout))
}

fn wasm_program(
    target: TestTarget,
    toolchain: &Toolchain,
    work: &Path,
    runner: &Path,
    libraries: &[PathBuf],
    settings: &LinkSettings,
) -> Result<Result<Vec<u8>, CompilerFailure>, String> {
    let wasm_target = match target {
        TestTarget::WasmJs => "-Xwasm-target=wasm-js",
        _ => "-Xwasm-target=wasm-wasi",
    };
    let library_path = std::env::join_paths(
        std::iter::once(&toolchain.stdlib)
            .chain(toolchain.test_library.iter())
            .chain(libraries),
    )
    .map_err(|e| e.to_string())?
    .into_string()
    .map_err(|_| "non-UTF8 library path".to_owned())?;
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let compile = |step: &str, arguments: Vec<String>| -> Result<Option<CompilerFailure>, String> {
        let (status, diagnostics) =
            super::super::common::kotlinc_server::kotlinc_compile_for_target(
                target.compilation_target(),
                &arguments,
                settings.language_version.as_deref(),
                settings.api_version.as_deref(),
            )
            .ok_or("exact-target persistent reference compiler unavailable")?;
        if status == 0 {
            return Ok(None);
        }
        Ok(Some(compiler_failure(status, step, &diagnostics)))
    };
    let runner_klib = work.join("runner-klib");
    let mut arguments = vec![
        wasm_target.to_owned(),
        "-Xir-produce-klib-dir".to_owned(),
        "-ir-output-name".to_owned(),
        "runner".to_owned(),
        "-ir-output-dir".to_owned(),
        text(&runner_klib),
        "-libraries".to_owned(),
        library_path.clone(),
    ];
    arguments.extend(settings.arguments.iter().cloned());
    arguments.push(text(runner));
    if let Some(rejected) = compile("Wasm runner", arguments)? {
        return Ok(Err(rejected));
    }
    let program = work.join("program");
    let mut arguments = vec![
        wasm_target.to_owned(),
        "-Xir-produce-js".to_owned(),
        "-libraries".to_owned(),
        library_path,
        format!("-Xinclude={}", text(&runner_klib)),
        "-ir-output-name".to_owned(),
        "reference".to_owned(),
        "-ir-output-dir".to_owned(),
        text(&program),
    ];
    arguments.extend(settings.arguments.iter().cloned());
    arguments.extend(settings.link_arguments.iter().cloned());
    if let Some(rejected) = compile("Wasm program", arguments)? {
        return Ok(Err(rejected));
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings")
        .arg(program.join("reference.mjs"))
        .current_dir(&program);
    let run = super::super::reference_recording_support::run_program_bounded(node);
    if !run.status.success() {
        return Err(format!(
            "the kotlinc-wasm program exited with {}:\n{}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    let mut stdout = run.stdout;
    // Kotlin/Wasm's JavaScript `print` is a `console.log`, which ends the runner's one call with a
    // line break the answer does not hold.
    if target == TestTarget::WasmJs && stdout.last() == Some(&b'\n') {
        stdout.pop();
    }
    Ok(Ok(stdout))
}

/// Assert that `target`'s reference program passes `box()`'s answer through verbatim, single-file
/// and module graph alike, and reports the compiler's own rejection.
pub(crate) fn assert_reference_program_answers(target: TestTarget) {
    let case = Path::new("Case.kt");
    for (source, expected) in [
        ("fun box() = \"OK\"\n", "OK"),
        (
            "fun box() = \"fail: first\\nsecond\\n\"\n",
            "fail: first\nsecond\n",
        ),
        (
            include_str!("../box_regressions/multimodule/packagedFinalModuleBox.kt"),
            "OK",
        ),
        (
            include_str!("../box_regressions/multimodule/multimoduleFriendDependency.kt"),
            "OK",
        ),
    ] {
        assert_eq!(
            answer(target, case, source),
            Ok(ReferenceAnswer::Returned(expected.to_owned())),
            "{target:?}: {source}"
        );
    }
    let Ok(ReferenceAnswer::Rejected(report)) = answer(target, case, "fun box() = missing\n")
    else {
        panic!("{target:?}: the platform kotlinc must reject an unresolved reference");
    };
    assert_eq!(
        super::super::common::reference_diagnostics::reference_error_blocks_from(&report),
        ["Case.kt:1:13: unresolved reference 'missing'."]
    );
}

/// The platform kotlinc compiles and runs a real Compose composition against the runtime KLIBs
/// the compose corpus provisions: `Recomposer` and `Composition` drive a composable with an
/// `if`/`else`, and a state write recomposes it. Compose publishes no `wasm-wasi` runtime.
pub(crate) fn assert_reference_composes(target: TestTarget) {
    assert_reference_runs_compose_program(
        target,
        "compositionRecomposes.kt",
        include_str!("../fixtures/compose_runtime_klib/compositionRecomposes.kt"),
    );
}

/// The platform kotlinc runs the shared `else if` chain regression, whose recompositions pin the
/// replace groups a chain's branches get.
pub(crate) fn assert_reference_composes_else_if_chain(target: TestTarget) {
    assert_reference_runs_compose_program(
        target,
        "ComposeElseIfChainGroups.kt",
        include_str!("../box_regressions/ComposeElseIfChainGroups.kt"),
    );
}

/// The platform kotlinc runs the shared two-module program whose library class stores a composable
/// callback in a property that its consumer reads, writes and runs in a composition.
pub(crate) fn assert_reference_composes_property_callback(target: TestTarget) {
    assert_reference_runs_compose_program(
        target,
        "CompiledPropertyProgram.kt",
        include_str!("../fixtures/klib_compiled_property/Program.kt"),
    );
}

fn assert_reference_runs_compose_program(target: TestTarget, name: &str, source: &str) {
    assert_ne!(
        target,
        TestTarget::WasmWasi,
        "the Compose runtime has no wasm-wasi KLIB"
    );
    assert_eq!(
        answer(target, Path::new(name), source),
        Ok(ReferenceAnswer::Returned("OK".to_owned())),
        "{target:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(name: &str, deps: &[&str], friends: &[&str]) -> ModuleUnit {
        ModuleUnit {
            name: name.to_owned(),
            deps: deps.iter().map(|&dep| dep.to_owned()).collect(),
            friends: friends.iter().map(|&friend| friend.to_owned()).collect(),
            files: Vec::new(),
            common_file_count: 0,
            java_files: Vec::new(),
            fragments: Vec::new(),
        }
    }

    #[test]
    fn the_runner_links_the_final_module_and_its_closure_in_plan_order() {
        let units = [
            unit("base", &[], &[]),
            unit("friend", &["base"], &[]),
            unit("unrelated", &[], &[]),
            unit("lib", &["base"], &[]),
            unit("main", &["friend", "lib"], &["friend"]),
        ];
        let built = units
            .iter()
            .map(|unit| (unit.name.clone(), PathBuf::from(format!("/{}", unit.name))))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            program_libraries(&units, &built),
            Ok((
                PathBuf::from("/main"),
                ["/base", "/friend", "/lib"].map(PathBuf::from).to_vec()
            ))
        );
    }
}
