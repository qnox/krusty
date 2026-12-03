//! A kotlinc-native oracle for an exact multimodule KLIB graph.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::compilation_target::CompilationTarget;
use krusty::fx_hash::{HashMap, HashSet};

use super::reference_recording_support::{
    kotlin_native_program_arguments, kotlin_native_root, recorded, run_program_bounded,
};

/// What kotlinc-native makes of an exact `// MODULE:` graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeModulesOutcome {
    /// The final module's compilation fails; the compiler's own report.
    Rejected(String),
    /// `box()`'s answer.
    Answer(String),
}

/// What kotlinc-native makes of an exact `// MODULE:` graph built as KLIB dependencies and a final
/// native program. `None` when kotlin-native is not provisioned and no recording exists.
///
/// Every non-final [`krusty::conformance::ModuleUnit`] is a real KLIB and must build. The final
/// unit sees only its declared dependency closure, with declared friends also passed through the
/// Native compiler's friend-module channel; if it fails, the failure is the outcome, recorded like
/// an answer. A folded `dependsOn` chain remains an HMPP compilation: its source files are
/// assigned to their original fragments and its refinement edges are preserved.
pub fn kotlin_native_multimodule_outcome(source: &str) -> Option<NativeModulesOutcome> {
    kotlin_native_multimodule_outcome_with(source, FragmentCompilation::Together)
}

/// How a unit's fragments are compiled: all in one session, as kotlinc's own Native box runner does,
/// or one session each, as a build that passes `-Xseparate-kmp-compilation` does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FragmentCompilation {
    Together,
    Separate,
}

/// [`kotlin_native_multimodule_outcome`] with the final unit's fragments compiled as `compilation`
/// says.
pub fn kotlin_native_multimodule_outcome_with(
    source: &str,
    compilation: FragmentCompilation,
) -> Option<NativeModulesOutcome> {
    let recorded_source = [("modules.kt", source)];
    // The recording follows what the oracle was given: a directive-selected test-only feature
    // supplies a JVM property to the compiler, so only those cases re-record. Every other case
    // keeps its recording.
    let (_, arguments) = native_module_sources(source);
    let mut fingerprint_arguments = vec![match compilation {
        FragmentCompilation::Together => "native-module-graph-v8-joint-fragments",
        FragmentCompilation::Separate => "native-module-graph-v9-separate-fragments",
    }
    .to_string()];
    fingerprint_arguments.extend(
        arguments
            .into_iter()
            .filter(|argument| argument.starts_with("-D")),
    );
    let files = recorded(
        CompilationTarget::Native,
        "multimodule-program",
        &recorded_source,
        &fingerprint_arguments,
        |work| kotlin_native_multimodule_live(work, source, compilation),
    )?;
    if let Some(reason) = files.get("rejected") {
        return Some(NativeModulesOutcome::Rejected(
            String::from_utf8(reason.clone()).expect("recorded text is UTF-8"),
        ));
    }
    let stdout = files
        .get("stdout")
        .expect("a multimodule box recording holds the program's stdout");
    let stdout = String::from_utf8(stdout.clone()).expect("recorded text is UTF-8");
    let (_, answer) = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .expect("a multimodule box program prints its framed answer");
    assert!(
        !answer.contains(krusty::backend::BOX_RESULT_FRAME),
        "a multimodule box program prints exactly one result frame"
    );
    Some(NativeModulesOutcome::Answer(answer.to_string()))
}

#[derive(Clone)]
struct BuiltNativeModule {
    klib: PathBuf,
    dependency_closure: Vec<PathBuf>,
}

/// The module graph one kotlinc-native unit is compiled against when its fragments are compiled one
/// session each: parsed blocks, the folded source-set representatives, the KLIBs already built, and
/// the standard library KLIB each common fragment names explicitly.
struct NativeFragmentGraph<'a> {
    module_blocks: &'a HashMap<&'a str, &'a krusty::conformance::ModuleBlock>,
    representatives: &'a HashMap<String, String>,
    built: &'a HashMap<String, BuiltNativeModule>,
    stdlib: &'a Path,
}

/// Prepare the whole case before splitting so every module sees the Native placeholder
/// expansion and the same case-wide language/API/opt-in configuration as the target compile.
fn native_module_sources(source: &str) -> (Vec<krusty::conformance::ModuleBlock>, Vec<String>) {
    let prepared =
        krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Native);
    let configuration = krusty::conformance::platform_compiler_configuration(
        &prepared,
        krusty::conformance::TestTarget::Native,
    )
    .expect("Native module directives select a supported compiler configuration");
    let modules = krusty::conformance::split_modules(&prepared)
        .expect("the kotlinc-native multimodule oracle requires a valid // MODULE: graph");
    // A directive-selected test-only feature needs the JVM property Kotlin's own test runner
    // supplies; the compiler server sets it on its JVM.
    let mut arguments = krusty::conformance::reference_jvm_properties(
        configuration.arguments.iter().map(String::as_str),
    );
    arguments.extend(configuration.arguments);
    (modules, arguments)
}

/// The final module of an exact `// MODULE:` graph, every other module of which kotlinc-native
/// built into a KLIB.
pub struct NativeModuleProgram {
    /// kotlinc-native's arguments for the final module but its fragments, sources, libraries and
    /// output.
    arguments: Vec<OsString>,
    /// The fragment arguments of the unit compiled in one session; empty for one fragment.
    together: Vec<OsString>,
    /// The fragment arguments of the unit compiled one session per fragment, each common fragment
    /// naming its libraries; empty for one fragment.
    separate: Vec<OsString>,
    /// The standard library KLIB a separately compiled common fragment names as its own.
    stdlib: PathBuf,
    /// The final module's name, as kotlinc-native names it.
    module_name: String,
    /// The final module's sources, then the runner that prints its framed `box()` answer.
    pub sources: Vec<PathBuf>,
    /// The KLIBs the final module links, in the order the oracle passes them.
    pub libraries: Vec<PathBuf>,
}

impl NativeModuleProgram {
    /// kotlinc-native's arguments compiling this module: its sources against its libraries, all
    /// but what it produces.
    fn arguments(&self, compilation: FragmentCompilation) -> Vec<OsString> {
        let mut arguments = self.arguments.clone();
        arguments.extend(self.module_name_arguments());
        arguments.extend(self.fragment_arguments(compilation).iter().cloned());
        arguments.extend(
            self.sources
                .iter()
                .map(|source| source.clone().into_os_string()),
        );
        arguments.extend(self.standard_library_arguments(compilation));
        for library in &self.libraries {
            arguments.push(OsString::from("-library"));
            arguments.push(library.clone().into_os_string());
        }
        arguments
    }

    /// A separate session cannot attach kotlinc-native's implicit standard library to a common
    /// fragment, so the platform leaf receives it through `-library` and each common fragment names
    /// it with `-Xfragment-dependency`; no other compilation names it.
    pub fn standard_library_arguments(&self, compilation: FragmentCompilation) -> Vec<OsString> {
        if compilation == FragmentCompilation::Separate && !self.separate.is_empty() {
            ["-nostdlib", "-library"]
                .map(OsString::from)
                .into_iter()
                .chain([self.stdlib.clone().into_os_string()])
                .collect()
        } else {
            Vec::new()
        }
    }

    /// `-module-name`, naming the module as kotlinc-native does.
    pub fn module_name_arguments(&self) -> [OsString; 2] {
        ["-module-name".into(), self.module_name.clone().into()]
    }

    /// The `-Xfragments` structure of this module as `compilation` compiles it, for any compiler
    /// of the module.
    pub fn fragment_arguments(&self, compilation: FragmentCompilation) -> &[OsString] {
        match compilation {
            FragmentCompilation::Together => &self.together,
            FragmentCompilation::Separate => &self.separate,
        }
    }
}

/// Build every module of `source`'s `// MODULE:` graph but the last into a KLIB with
/// kotlinc-native, under `work`; `None` when kotlin-native is not provisioned.
pub fn kotlin_native_module_klibs(work: &Path, source: &str) -> Option<NativeModuleProgram> {
    Some(build_module_klibs(&kotlin_native_root()?, work, source))
}

fn kotlin_native_multimodule_live(
    work: &Path,
    source: &str,
    compilation: FragmentCompilation,
) -> Option<BTreeMap<String, Vec<u8>>> {
    let native_root = kotlin_native_root()?;
    let program = kotlin_native_module_klibs(work, source)?;
    let mut arguments = program.arguments(compilation);
    arguments.extend(kotlin_native_program_arguments(&native_root));
    arguments.extend(["-produce", "program", "-output"].map(OsString::from));
    arguments.push(work.join("program").into_os_string());
    let output = super::common::kotlin_native_server::kotlinc_native(&native_root, &arguments);
    if output.status != 0 {
        // Only a failure the compiler itself reports is its rejection of the program. A crash
        // or a refused launch without such a line is an environment failure, and recording it
        // would cache it as the oracle's answer.
        if let Some(reason) = output
            .stderr
            .lines()
            .find(|line| line.starts_with("exception:") || line.starts_with("error:"))
        {
            return Some(BTreeMap::from([(
                "rejected".to_string(),
                reason.as_bytes().to_vec(),
            )]));
        }
    }
    assert!(
        output.status == 0,
        "kotlinc-native rejected the final module (status {}):\n{}",
        output.status,
        output.stderr
    );
    let executable = work.join("program.kexe");
    let run = run_program_bounded(Command::new(&executable));
    assert!(
        run.status.success(),
        "the kotlinc-native multimodule program exited with {}:\n{}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    Some(BTreeMap::from([("stdout".to_string(), run.stdout)]))
}

fn build_module_klibs(native_root: &Path, work: &Path, source: &str) -> NativeModuleProgram {
    let compiler = native_root.join("bin/kotlinc-native");
    let (modules, compiler_arguments) = native_module_sources(source);
    // The libraries a case's directives add (the atomicfu runtime for `// WITH_ATOMICFU`), which
    // every module compiles against, as kotlinc's own box tests pass them.
    let case_libraries = krusty::toolchain::klib_libraries_for(source, CompilationTarget::Native)
        .unwrap_or_else(|reason| panic!("{reason}"));
    let units = krusty::conformance::module_units(&modules);
    assert!(
        !units.is_empty(),
        "the kotlinc-native multimodule oracle requires a built unit"
    );
    let stdlib = native_root.join("klib/common/stdlib");
    assert!(
        stdlib.is_dir(),
        "the Kotlin/Native distribution has no stdlib KLIB at {}",
        stdlib.display()
    );
    // `module_units` assigns a folded source set to its first built representative. Reconstruct
    // that name map so a common fragment's own dependency declarations can name the KLIB the graph
    // built for them.
    let mut representatives = HashMap::<String, String>::default();
    for unit in &units {
        for fragment in &unit.fragments {
            representatives
                .entry(fragment.name.clone())
                .or_insert_with(|| unit.name.clone());
        }
    }
    let module_blocks = modules
        .iter()
        .map(|module| (module.name.as_str(), module))
        .collect::<HashMap<_, _>>();

    let final_index = units.len() - 1;
    let mut built = HashMap::<String, BuiltNativeModule>::default();
    for (index, unit) in units.iter().enumerate() {
        assert!(
            unit.java_files.is_empty(),
            "kotlinc-native module {} contains Java sources",
            unit.name
        );
        let final_unit = index == final_index;
        let unit_root = work.join(format!("module-{index:04}"));
        let (source_paths, runner_path) =
            write_native_module_sources(&unit_root, &unit.files, final_unit);

        let mut libraries = case_libraries.clone();
        let mut seen_libraries = libraries.iter().cloned().collect::<HashSet<_>>();
        for dependency in &unit.deps {
            let dependency = built.get(dependency).unwrap_or_else(|| {
                panic!(
                    "kotlinc-native module {} dependency {dependency} was not built",
                    unit.name
                )
            });
            if seen_libraries.insert(dependency.klib.clone()) {
                libraries.push(dependency.klib.clone());
            }
            for transitive in &dependency.dependency_closure {
                if seen_libraries.insert(transitive.clone()) {
                    libraries.push(transitive.clone());
                }
            }
        }

        let friend_paths = unit
            .friends
            .iter()
            .map(|friend| {
                built
                    .get(friend)
                    .unwrap_or_else(|| {
                        panic!(
                            "kotlinc-native module {} friend {friend} was not built",
                            unit.name
                        )
                    })
                    .klib
                    .clone()
            })
            .collect::<Vec<_>>();
        // Only the arguments are used: the persistent server runs the compiler.
        let mut command = Command::new(&compiler);
        command.args(&compiler_arguments);
        if !friend_paths.is_empty() {
            command.arg("-friend-modules").arg(
                std::env::join_paths(&friend_paths)
                    .expect("kotlinc-native friend KLIB paths are representable"),
            );
        }
        let arguments = command.get_args().map(OsString::from).collect();
        let mut together = Command::new(&compiler);
        native_fragment_arguments(
            &mut together,
            unit,
            &source_paths,
            runner_path.as_deref(),
            None,
        );
        let mut separate = Command::new(&compiler);
        native_fragment_arguments(
            &mut separate,
            unit,
            &source_paths,
            runner_path.as_deref(),
            Some(&NativeFragmentGraph {
                module_blocks: &module_blocks,
                representatives: &representatives,
                built: &built,
                stdlib: &stdlib,
            }),
        );
        let module = NativeModuleProgram {
            module_name: unit.name.clone(),
            arguments,
            together: together.get_args().map(OsString::from).collect(),
            separate: separate.get_args().map(OsString::from).collect(),
            stdlib: stdlib.clone(),
            sources: source_paths.into_iter().chain(runner_path).collect(),
            libraries,
        };
        if final_unit {
            return module;
        }
        let klib = unit_root.join(format!("{}.klib", unit.name));
        let mut arguments = module.arguments(FragmentCompilation::Together);
        arguments.extend(["-produce", "library", "-output"].map(OsString::from));
        arguments.push(klib.clone().into_os_string());
        let output = super::common::kotlin_native_server::kotlinc_native(native_root, &arguments);
        assert!(
            output.status == 0,
            "kotlinc-native rejected module {} (status {}):\n{}",
            unit.name,
            output.status,
            output.stderr
        );
        assert!(
            klib.is_file(),
            "kotlinc-native accepted module {} but wrote no KLIB at {}",
            unit.name,
            klib.display()
        );
        built.insert(
            unit.name.clone(),
            BuiltNativeModule {
                klib,
                dependency_closure: module.libraries,
            },
        );
    }
    unreachable!("the final unit returns its program")
}

/// Select the callable the final module's generated runner can invoke. Libraries are not in this
/// source set, and only parsed top-level declarations can supply the box entry.
pub(crate) fn box_call_in_final_unit(sources: &[(String, String)]) -> Result<String, &'static str> {
    let named = sources
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let mut diags = krusty::diag::DiagSink::new();
    let files = super::common::parse_source_set_named(&named, &mut diags)
        .ok_or("cannot parse the final Native module's box sources")?;
    let mut selected = None;
    for file in files {
        for &declaration in &file.decls {
            let krusty::ast::Decl::Fun(function) = file.decl(declaration) else {
                continue;
            };
            if function.name != "box"
                || !function.params.is_empty()
                || function.receiver.is_some()
                || !function.type_params.is_empty()
                || function.context_count != 0
                || function.is_suspend()
                || function.visibility.is_private()
                || matches!(function.body, krusty::ast::FunBody::None)
                || file
                    .expect_decls
                    .iter()
                    .any(|header| header.declaration == declaration)
            {
                continue;
            }
            if selected.is_some() {
                return Err(
                    "the final Native module has multiple executable top-level box() entries",
                );
            }
            // The runner stays in the root package so its main entry is unchanged. Quote the
            // parsed package components when rendering a Kotlin call, including escaped keywords.
            selected = Some(match &file.package {
                Some(package) => format!(
                    "{}.box",
                    package
                        .split('.')
                        .map(|component| format!("`{component}`"))
                        .collect::<Vec<_>>()
                        .join(".")
                ),
                None => "box".to_string(),
            });
        }
    }
    selected.ok_or("the final Native module has no executable top-level box() entry")
}

/// The `main` a reference program runs: it calls the selected `box` and prints its answer after
/// [`krusty::backend::BOX_RESULT_FRAME`], the frame every runnable lane reads its verdict from. One
/// `print` writes both, since Kotlin/Wasm's JavaScript `print` ends every call with a line break.
pub(crate) fn box_runner_source(call: &str) -> String {
    let frame = krusty::backend::BOX_RESULT_FRAME.replace('\0', "\\u0000");
    format!("fun main() {{ val answer = {call}(); print(\"{frame}\" + answer) }}\n")
}

fn write_native_module_sources(
    unit_root: &Path,
    sources: &[(String, String)],
    with_runner: bool,
) -> (Vec<PathBuf>, Option<PathBuf>) {
    let paths = sources
        .iter()
        .enumerate()
        .map(|(index, (name, source))| {
            let root = unit_root.join(format!("source-{index:04}"));
            let leaf = name.rsplit('/').next().unwrap_or(name);
            let path = root.join(format!("{leaf}.kt"));
            std::fs::create_dir_all(&root).expect("create kotlinc-native module source directory");
            std::fs::write(&path, source).expect("write kotlinc-native module source");
            path
        })
        .collect::<Vec<_>>();
    let runner = with_runner.then(|| {
        let path = unit_root.join("KrustyNativeBoxRunner.kt");
        std::fs::create_dir_all(unit_root).expect("create final kotlinc-native module directory");
        let call = box_call_in_final_unit(sources).expect("select the final Native box entry");
        std::fs::write(&path, box_runner_source(&call)).expect("write kotlinc-native box runner");
        path
    });
    (paths, runner)
}

/// The `-Xfragments` arguments of `unit`: all its fragments in one session, as kotlinc's own Native
/// box runner compiles them (`graph` is `None`), or one session each (`graph`), where every common
/// fragment also names the libraries it is compiled against.
fn native_fragment_arguments(
    command: &mut Command,
    unit: &krusty::conformance::ModuleUnit,
    source_paths: &[PathBuf],
    runner_path: Option<&Path>,
    graph: Option<&NativeFragmentGraph<'_>>,
) {
    if unit.fragments.len() <= 1 {
        return;
    }
    command.arg("-Xmulti-platform");
    if graph.is_some() {
        command.arg("-Xseparate-kmp-compilation");
    }
    let mut offset = 0;
    for (index, fragment) in unit.fragments.iter().enumerate() {
        command.arg(format!("-Xfragments={}", fragment.name));
        for path in &source_paths[offset..offset + fragment.kotlin_file_count] {
            command.arg(format!(
                "-Xfragment-sources={}:{}",
                fragment.name,
                path.to_string_lossy()
            ));
        }
        offset += fragment.kotlin_file_count;
        if index + 1 == unit.fragments.len() {
            if let Some(path) = runner_path {
                command.arg(format!(
                    "-Xfragment-sources={}:{}",
                    fragment.name,
                    path.to_string_lossy()
                ));
            }
        }
        for refined in &fragment.refines {
            command.arg(format!("-Xfragment-refines={}:{refined}", fragment.name));
        }
        // The platform leaf takes its dependencies from `-library`/`-friend-modules`. Every common
        // fragment must instead identify which of those KLIBs belongs to that fragment.
        let Some(graph) = graph.filter(|_| index + 1 != unit.fragments.len()) else {
            continue;
        };
        command.arg(format!(
            "-Xfragment-dependency={}:{}",
            fragment.name,
            graph.stdlib.to_string_lossy()
        ));
        let block = graph
            .module_blocks
            .get(fragment.name.as_str())
            .expect("every HMPP fragment came from a parsed module block");
        for (dependencies, argument) in [
            (&block.deps, "-Xfragment-dependency"),
            (&block.friends, "-Xfragment-friend-dependency"),
        ] {
            for dependency in dependencies {
                let representative = graph
                    .representatives
                    .get(dependency)
                    .map(String::as_str)
                    .unwrap_or(dependency);
                if representative == unit.name {
                    continue;
                }
                let klib = &graph
                    .built
                    .get(representative)
                    .unwrap_or_else(|| {
                        panic!(
                            "kotlinc-native fragment {} dependency {representative} was not built",
                            fragment.name
                        )
                    })
                    .klib;
                command.arg(format!(
                    "{argument}={}:{}",
                    fragment.name,
                    klib.to_string_lossy()
                ));
            }
        }
    }
    assert_eq!(
        offset,
        source_paths.len(),
        "every kotlinc-native module source belongs to one HMPP fragment"
    );
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    // PLATFORM-SPECIFIC: Native oracle configuration and prepared module inputs, not JVM ABI.
    #[test]
    fn every_native_module_receives_prepared_sources_and_case_language_settings() {
        let source = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
                      // JVM_TARGET: 1.8\n\
                      // MODULE: lib\n// FILE: W.kt\n\
                      OPTIONAL_JVM_INLINE_ANNOTATION\n\
                      value class W(val value: Int) { companion { fun answer() = 1 } }\n\
                      // MODULE: main(lib)\n// FILE: Main.kt\n\
                      fun box() = if (W.answer() == 1) \"OK\" else \"fail\"\n";
        let (modules, arguments) = native_module_sources(source);
        let expected = vec![
            krusty::conformance::ModuleBlock {
                name: "lib".to_owned(),
                deps: Vec::new(),
                friends: Vec::new(),
                depends_on: Vec::new(),
                files: vec![(
                    "W".to_owned(),
                    "// LANGUAGE: +CompanionBlocksAndExtensions\n// JVM_TARGET: 1.8\n\n\
                     // FILE: W.kt\n\n\
                     value class W(val value: Int) { companion { fun answer() = 1 } }\n"
                        .to_owned(),
                )],
                java_files: Vec::new(),
            },
            krusty::conformance::ModuleBlock {
                name: "main".to_owned(),
                deps: vec!["lib".to_owned()],
                friends: Vec::new(),
                depends_on: Vec::new(),
                files: vec![(
                    "Main".to_owned(),
                    format!(
                        "{}// FILE: Main.kt\nfun box() = if (W.answer() == 1) \"OK\" else \"fail\"\n",
                        "\n".repeat(7)
                    ),
                )],
                java_files: Vec::new(),
            },
        ];
        assert_eq!(modules, expected);
        let flags = krusty::features::FeatureTable::for_version(
            krusty::kotlin_version::environment_release(),
        )
        .expect("the pinned feature table")
        .language_arguments("+CompanionBlocksAndExtensions");
        let mut expected =
            krusty::conformance::reference_jvm_properties(flags.iter().map(String::as_str));
        expected.extend(flags);
        assert_eq!(arguments, expected);
    }

    #[test]
    fn the_runner_calls_the_box_in_its_declaring_final_unit_file() {
        let source = include_str!("../box_regressions/multimodule/packagedFinalModuleBox.kt");
        let modules =
            krusty::conformance::split_modules(source).expect("valid packaged module graph");
        let unit = krusty::conformance::module_units(&modules)
            .pop()
            .expect("the main module is built last");
        let root = super::super::common::scratch_dir().expect("private runner test directory");
        let (_, runner) = write_native_module_sources(&root, &unit.files, true);
        let runner = runner.expect("the final unit gets a runner");
        let frame = krusty::backend::BOX_RESULT_FRAME.replace('\0', "\\u0000");
        assert_eq!(
            std::fs::read_to_string(runner).expect("read generated runner"),
            format!(
                "fun main() {{ val answer = `packageentry`.`when`.box(); print(\"{frame}\" + answer) }}\n"
            )
        );
    }

    #[test]
    fn a_helper_package_and_non_entry_boxes_do_not_replace_a_root_box() {
        let sources = [
            (
                "Members.kt",
                "package members\nclass Holder { fun box() = \"member\" }",
            ),
            (
                "Extension.kt",
                "package extensions\nfun String.box() = this",
            ),
            (
                "Private.kt",
                "package hidden\nprivate fun box() = \"private\"",
            ),
            ("Generic.kt", "package generic\nfun <T> box() = \"generic\""),
            (
                "Suspend.kt",
                "package suspended\nsuspend fun box() = \"suspend\"",
            ),
            ("Main.kt", "fun box() = \"OK\""),
        ]
        .map(|(name, source)| (name.to_string(), source.to_string()));
        assert_eq!(box_call_in_final_unit(&sources), Ok("box".to_string()));
    }

    #[test]
    fn a_refined_actual_box_is_selected_instead_of_its_expect_header() {
        let sources = [
            ("Common.kt", "package refinement\nexpect fun box(): String"),
            ("Main.kt", "package refinement\nactual fun box() = \"OK\""),
        ]
        .map(|(name, source)| (name.to_string(), source.to_string()));
        assert_eq!(
            box_call_in_final_unit(&sources),
            Ok("`refinement`.box".to_string())
        );
    }

    #[test]
    fn missing_and_ambiguous_final_boxes_are_rejected_without_a_package_fallback() {
        let missing = [("Main.kt".to_string(), "fun helper() = \"OK\"".to_string())];
        assert_eq!(
            box_call_in_final_unit(&missing),
            Err("the final Native module has no executable top-level box() entry")
        );
        let ambiguous = [
            ("First.kt", "package first\nfun box() = \"first\""),
            ("Second.kt", "package second\nfun box() = \"second\""),
        ]
        .map(|(name, source)| (name.to_string(), source.to_string()));
        assert_eq!(
            box_call_in_final_unit(&ambiguous),
            Err("the final Native module has multiple executable top-level box() entries")
        );
    }

    #[test]
    fn a_unit_compiles_its_fragments_together_like_kotlincs_native_runner() {
        let modules = krusty::conformance::split_modules(
            "// MODULE: common\nexpect fun answer(): String\n\
             // MODULE: main()()(common)\nactual fun answer() = \"OK\"\n",
        )
        .expect("test graph is valid");
        let unit = krusty::conformance::module_units(&modules)
            .pop()
            .expect("the platform unit folds its common fragment");
        let source_paths = [
            PathBuf::from("/work/common.kt"),
            PathBuf::from("/work/main.kt"),
        ];
        let runner = Path::new("/work/KrustyNativeBoxRunner.kt");
        let mut command = Command::new("kotlinc-native");

        native_fragment_arguments(&mut command, &unit, &source_paths, Some(runner), None);

        let arguments = command.get_args().collect::<Vec<&OsStr>>();
        assert_eq!(
            arguments,
            [
                "-Xmulti-platform",
                "-Xfragments=common",
                "-Xfragment-sources=common:/work/common.kt",
                "-Xfragments=main",
                "-Xfragment-sources=main:/work/main.kt",
                "-Xfragment-sources=main:/work/KrustyNativeBoxRunner.kt",
                "-Xfragment-refines=main:common",
            ]
            .map(OsStr::new)
        );
    }
}
