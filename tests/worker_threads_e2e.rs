//! A module's files are checked and lowered by a fixed pool of threads once their signatures are
//! final. What the compilation produces must not depend on how many threads the pool has: the
//! same classes, byte for byte and in the same order, and the same diagnostics in the same order.

use std::num::NonZeroUsize;

use crate::common;

use krusty::compilation_target::CompilationTarget;
use krusty::diag::DiagSink;
use krusty::features::Session;
use krusty::source::SourceInput;

/// Files that use one another's declarations, inline one another's functions, and contribute to
/// one multifile facade, so their lowering reads the module from every side.
const MODULE: &[(&str, &str)] = &[
    (
        "Shapes.kt",
        "package demo\n\
         sealed interface Shape { val name: String }\n\
         data class Circle(val radius: Double) : Shape { override val name get() = \"circle\" }\n\
         data class Square(val side: Double) : Shape { override val name get() = \"square\" }\n\
         inline fun <T> Shape.describe(render: (String) -> T): T = render(name)\n",
    ),
    (
        "Areas.kt",
        "package demo\n\
         fun Shape.area(): Double = when (this) {\n\
             is Circle -> 3.14159 * radius * radius\n\
             is Square -> side * side\n\
         }\n\
         val unit: Shape = Square(1.0)\n",
    ),
    (
        "TextA.kt",
        "@file:JvmName(\"Text\")\n@file:JvmMultifileClass\n\
         package demo\n\
         fun shout(text: String): String = text.uppercase() + \"!\"\n",
    ),
    (
        "TextB.kt",
        "@file:JvmName(\"Text\")\n@file:JvmMultifileClass\n\
         package demo\n\
         fun whisper(text: String): String = text.lowercase() + \"...\"\n",
    ),
    (
        "Registry.kt",
        "package demo\n\
         object Registry {\n\
             private val shapes = mutableListOf<Shape>()\n\
             fun add(shape: Shape) = apply { shapes += shape }\n\
             fun total(): Double = shapes.sumOf { it.area() }\n\
             fun names(): List<String> = shapes.map { shape -> shape.describe { shout(it) } }\n\
         }\n",
    ),
    (
        "Main.kt",
        "package demo\n\
         fun box(): String {\n\
             Registry.add(Circle(1.0)).add(unit)\n\
             val names = Registry.names().joinToString { whisper(it) }\n\
             return if (Registry.total() > 4.0 && names == \"circle!..., square!...\") \"OK\" else names\n\
         }\n",
    ),
];

/// A body error in an early file and another in a late one. The files before, between and after
/// them are sound.
const FAILING_MODULE: &[(&str, &str)] = &[
    ("First.kt", "package broken\nfun first(): Int = 1\n"),
    (
        "Second.kt",
        "package broken\nfun second(): Int {\n    val text: String = first()\n    return text.length\n}\n",
    ),
    (
        "Third.kt",
        "package broken\nfun third(): Int = first() + second()\n",
    ),
    (
        "Fourth.kt",
        "package broken\nfun fourth(): String = third()\n",
    ),
    ("Fifth.kt", "package broken\nfun fifth(): Int = first() + third()\n"),
    // Declarations whose checks recover differently once the module has errors (an interface
    // delegation, declaration and type-use annotations), in a file after the failing ones.
    (
        "Sixth.kt",
        "package broken\n\
         @Target(AnnotationTarget.CLASS, AnnotationTarget.TYPE)\n\
         annotation class Marked\n\
         interface Named { val name: String }\n\
         @Marked class ByName(named: Named) : Named by named\n\
         fun marked(value: @Marked String): @Marked String = value\n",
    ),
];

/// Files whose parameter defaults and inline bodies read one another's declarations and declare
/// classes of their own: a default that is a lambda building an object, a constructor default
/// that reads an earlier parameter, an inline body with an anonymous object.
const DEFAULTS_MODULE: &[(&str, &str)] = &[
    (
        "Limits.kt",
        "package defaults\n\
         const val STEP = 2\n\
         fun limit(base: Int = STEP * 3): Int = base\n\
         inline fun <T> twice(value: T, combine: (T, T) -> T = { first, _ -> first }): T =\n    \
             combine(value, value)\n",
    ),
    (
        "Labels.kt",
        "package defaults\n\
         interface Label { fun text(): String }\n\
         fun label(\n    \
             prefix: String = \"n\",\n    \
             make: (String) -> Label = { name -> object : Label { override fun text() = prefix + name } },\n\
         ): Label = make(limit().toString())\n",
    ),
    (
        "Counters.kt",
        "package defaults\n\
         class Counter(val start: Int = limit(), val step: Int = start + STEP) {\n    \
             fun next(times: Int = twice(step)): Int = start + step * times\n\
         }\n\
         inline fun counted(count: Int = Counter().next(), crossinline render: (Int) -> String): String {\n    \
             val shown = object { fun show() = render(count) }\n    \
             return shown.show()\n\
         }\n",
    ),
    (
        "Main.kt",
        "package defaults\n\
         fun box(): String {\n    \
             val text = counted { it.toString() } + label().text()\n    \
             return if (text == \"70n6\") \"OK\" else text\n\
         }\n",
    ),
];

/// An error in a parameter default of the first file and of the third, and one in an inline
/// body of the last. The file between them is sound.
const FAILING_DEFAULTS_MODULE: &[(&str, &str)] = &[
    (
        "First.kt",
        "package broken\nfun first(count: Int = \"one\"): Int = count\n",
    ),
    (
        "Second.kt",
        "package broken\nfun second(): Int = 2\n",
    ),
    (
        "Third.kt",
        "package broken\ninline fun third(text: String = 3): String = text\n",
    ),
    (
        "Fourth.kt",
        "package broken\ninline fun fourth(): Int {\n    val text: String = 4\n    return text.length\n}\n",
    ),
];

struct Compiled {
    classes: Vec<(String, Vec<u8>)>,
    /// Every diagnostic as the command line prints it: file, line, column, message and source
    /// excerpt, in report order.
    diagnostics: String,
}

/// How a compilation takes a module's files through checking and lowering.
#[derive(Clone, Copy)]
enum Files {
    /// As jobs on a pool of this many threads.
    Pooled(usize),
    /// One after another on the calling thread, each lowered for the target once the whole
    /// module is checked: the path a compilation with a module transform takes.
    InOrder,
}

/// A transform that changes nothing.
struct Untouched;

impl krusty::compiler::CheckedModuleTransform for Untouched {
    fn transform(
        &mut self,
        _: &mut [krusty::compiler::ModuleFile<'_>],
        _: &krusty::compiler::ModuleTransformContext<'_>,
        _: &mut DiagSink,
    ) {
    }
}

fn session(files: Files) -> Session {
    let settings = krusty::language_settings::LanguageSettings::from_environment();
    let session = Session::from(settings.features);
    match files {
        Files::Pooled(threads) => {
            session.with_worker_threads(NonZeroUsize::new(threads).expect("a pool has a thread"))
        }
        Files::InOrder => session,
    }
}

/// Every artifact `backend` emits for an analyzed module whose files are taken as `files` says.
fn emit<B: krusty::compiler::Backend>(
    analysis: impl Into<krusty::frontend::StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    files: Files,
    diags: &mut DiagSink,
) -> Vec<(String, Vec<u8>)> {
    let mut artifacts = Vec::new();
    let mut untouched = Untouched;
    krusty::compiler::emit_analyzed_transforming(
        analysis,
        stems,
        backend,
        match files {
            Files::Pooled(_) => None,
            Files::InOrder => Some(&mut untouched),
        },
        diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    artifacts
}

fn compile(sources: &[(&str, &str)], files: Files) -> Compiled {
    let stems = common::source_set_compile::source_stems(sources);
    let inputs: Vec<SourceInput<'_>> =
        common::source_set_compile::source_inputs(sources, &stems, 0, None);
    let jdk = common::jdk_modules();
    let api_version = krusty::language_settings::LanguageSettings::from_environment().api_version;
    let session = session(files);
    let mut diags = DiagSink::new();
    let classes = common::on_compiler_thread(|| {
        let cp = common::cached_classpath(&[common::stdlib_jar()], Some(jdk.as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
                .expect("JVM provider initialization")
                .with_api_version(api_version),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            common::with_native_plugins(CompilationTarget::Jvm, platform),
            &session,
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diags,
        );
        emit(
            analysis,
            &stems,
            &krusty_jvm::JvmBackend::new(cp),
            files,
            &mut diags,
        )
    });
    Compiled {
        classes,
        diagnostics: diags.render_all(sources, krusty::diag::DiagnosticNames::Hidden),
    }
}

/// Compile `sources` as one whole program: for a backend that keeps every lowered file and emits
/// the module once all of them are in.
fn compile_whole_program<B: krusty::compiler::Backend + Sync>(
    sources: &[(&str, &str)],
    platform: Box<dyn krusty::libraries::SemanticPlatform>,
    backend: &B,
    files: Files,
) -> Compiled {
    let stems = common::source_set_compile::source_stems(sources);
    let inputs: Vec<SourceInput<'_>> =
        common::source_set_compile::source_inputs(sources, &stems, 0, None);
    let session = session(files);
    let mut diags = DiagSink::new();
    let classes = common::on_compiler_thread(|| {
        let analysis = krusty::frontend::analyze_source_set_streaming(
            &inputs,
            krusty::frontend::PlatformProvider::new(backend.compilation_target(), platform),
            &session,
            &mut diags,
        );
        emit(analysis, &stems, backend, files, &mut diags)
    });
    Compiled {
        classes,
        diagnostics: diags.render_all(sources, krusty::diag::DiagnosticNames::Hidden),
    }
}

fn compile_wasm(
    sources: &[(&str, &str)],
    target: krusty_wasm::WasmTarget,
    files: Files,
) -> Compiled {
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(match target {
        krusty_wasm::WasmTarget::Js => CompilationTarget::WasmJs,
        krusty_wasm::WasmTarget::Wasi => CompilationTarget::WasmWasi,
    })
    .expect("the exact target's stdlib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open the target stdlib");
    let backend = krusty_wasm::WasmBackend::new(target).with_entry(krusty::backend::Entry::Box);
    compile_whole_program(sources, Box::new(libraries), &backend, files)
}

/// `None` when this host has no Native target or no selected Native stdlib.
fn compile_native(sources: &[(&str, &str)], files: Files) -> Option<Compiled> {
    let target = krusty_native::NativeTarget::host()?;
    let inputs = common::native_backend::native_library_inputs(&[])?;
    let (libraries, _) = krusty_native::NativeKlibInputs::open(
        &inputs,
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
    )
    .expect("open the Native stdlib")
    .into_parts();
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    Some(compile_whole_program(
        sources,
        Box::new(libraries),
        &backend,
        files,
    ))
}

/// `compiled` holds the same classes as `expected`, byte for byte and in the same order.
fn assert_same_classes(compiled: &Compiled, expected: &Compiled, how: &str) {
    let names = |compiled: &Compiled| -> Vec<String> {
        compiled
            .classes
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    };
    assert_eq!(names(compiled), names(expected), "{how}");
    for ((name, bytes), (_, expected)) in compiled.classes.iter().zip(&expected.classes) {
        assert!(bytes == expected, "{name} differs {how}");
    }
}

#[test]
fn a_module_compiles_to_the_same_classes_on_any_number_of_threads() {
    let one = compile(MODULE, Files::Pooled(1));
    assert_eq!(one.diagnostics, "");
    let names: Vec<&str> = one.classes.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"demo/Registry.class"), "{names:?}");
    assert!(names.contains(&"demo/Text.class"), "{names:?}");
    for threads in [2, 3, 8] {
        // Which thread takes which file differs from run to run, so each size runs a few times.
        for _ in 0..4 {
            let many = compile(MODULE, Files::Pooled(threads));
            assert_eq!(many.diagnostics, one.diagnostics, "{threads} threads");
            assert_same_classes(&many, &one, &format!("on {threads} threads"));
        }
    }
}

/// The pool is compared with the path that never starts it: the files checked one after another,
/// each knowing what the files before it reported.
#[test]
fn a_module_compiles_on_the_pool_to_what_it_compiles_to_in_order() {
    let in_order = compile(MODULE, Files::InOrder);
    assert_eq!(in_order.diagnostics, "");
    for threads in [1, 3] {
        let pooled = compile(MODULE, Files::Pooled(threads));
        assert_eq!(
            pooled.diagnostics, in_order.diagnostics,
            "{threads} threads"
        );
        assert_same_classes(&pooled, &in_order, &format!("on {threads} threads"));
    }
}

/// What the failing module reports, whichever way its files are taken.
fn failing_module_diagnostics() -> String {
    if krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    )
    .has(krusty::kotlin_version::Quirk::ValueMismatchUsesOuterExpressionSpan)
    {
        "\
Second.kt:3:22: error: initializer type mismatch: expected 'String', actual 'Int'.
    val text: String = first()
                     ^
Fourth.kt:2:24: error: return type mismatch: expected 'String', actual 'Int'.
fun fourth(): String = third()
                       ^^^^^^^
"
        .to_owned()
    } else {
        "\
Second.kt:3:24: error: initializer type mismatch: expected 'String', actual 'Int'.
    val text: String = first()
                       ^^^^^
Fourth.kt:2:24: error: return type mismatch: expected 'String', actual 'Int'.
fun fourth(): String = third()
                       ^^^^^^^
"
        .to_owned()
    }
}

#[test]
fn a_failing_module_reports_the_same_diagnostics_on_any_number_of_threads() {
    let expected_diagnostics = failing_module_diagnostics();
    let one = compile(FAILING_MODULE, Files::Pooled(1));
    assert_eq!(one.diagnostics, expected_diagnostics);
    // The file before the first error is emitted, and no file after it is.
    let names: Vec<&str> = one.classes.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["broken/FirstKt.class"]);
    for threads in [2, 3, 8] {
        for _ in 0..4 {
            let many = compile(FAILING_MODULE, Files::Pooled(threads));
            assert_eq!(many.diagnostics, expected_diagnostics, "{threads} threads");
            assert_same_classes(&many, &one, &format!("on {threads} threads"));
        }
    }
}

/// A pooled file is checked without knowing what the files before it reported from their
/// bodies; in order, it knows. The module reports the same either way. In order, nothing of a
/// failed module is lowered, because lowering waits for the whole module.
#[test]
fn a_failing_module_reports_on_the_pool_what_it_reports_in_order() {
    let in_order = compile(FAILING_MODULE, Files::InOrder);
    assert_eq!(in_order.diagnostics, failing_module_diagnostics());
    assert!(in_order.classes.is_empty());
}

/// Parameter defaults and inline bodies are checked before any file's ordinary bodies, each
/// file's on the pool, and what they declare is published in source order.
#[test]
fn defaults_and_inline_bodies_compile_to_the_same_classes_on_any_number_of_threads() {
    let one = compile(DEFAULTS_MODULE, Files::Pooled(1));
    assert_eq!(one.diagnostics, "");
    let names: Vec<&str> = one.classes.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"defaults/Counter.class"), "{names:?}");
    let in_order = compile(DEFAULTS_MODULE, Files::InOrder);
    assert_eq!(in_order.diagnostics, "");
    assert_same_classes(&in_order, &one, "in order");
    for threads in [2, 3, 8] {
        for _ in 0..4 {
            let many = compile(DEFAULTS_MODULE, Files::Pooled(threads));
            assert_eq!(many.diagnostics, one.diagnostics, "{threads} threads");
            assert_same_classes(&many, &one, &format!("on {threads} threads"));
        }
    }
}

/// What the module with failing defaults reports, whichever way its files are taken.
const FAILING_DEFAULTS_MODULE_DIAGNOSTICS: &str = "\
First.kt:2:22: error: initializer type mismatch: expected 'Int', actual 'String'.
fun first(count: Int = \"one\"): Int = count
                     ^
Third.kt:2:31: error: initializer type mismatch: expected 'String', actual 'Int'.
inline fun third(text: String = 3): String = text
                              ^
Fourth.kt:3:22: error: initializer type mismatch: expected 'String', actual 'Int'.
    val text: String = 4
                     ^
";

#[test]
fn failing_defaults_and_inline_bodies_report_the_same_diagnostics_on_any_number_of_threads() {
    let in_order = compile(FAILING_DEFAULTS_MODULE, Files::InOrder);
    assert_eq!(in_order.diagnostics, FAILING_DEFAULTS_MODULE_DIAGNOSTICS);
    for threads in [1, 2, 3, 8] {
        for _ in 0..4 {
            let pooled = compile(FAILING_DEFAULTS_MODULE, Files::Pooled(threads));
            assert_eq!(
                pooled.diagnostics, FAILING_DEFAULTS_MODULE_DIAGNOSTICS,
                "{threads} threads"
            );
            assert!(pooled.classes.is_empty(), "{threads} threads");
        }
    }
}

/// A whole program compiled on `threads` threads, a few times each because which thread takes
/// which file differs from run to run, is what it is when no pool starts.
fn assert_whole_program_is_the_same_on_any_number_of_threads(
    what: &str,
    compile: impl Fn(Files) -> Compiled,
) -> Compiled {
    let in_order = compile(Files::InOrder);
    for threads in [1, 2, 3, 8] {
        for _ in 0..3 {
            let pooled = compile(Files::Pooled(threads));
            let how = format!("for {what} on {threads} threads");
            assert_eq!(pooled.diagnostics, in_order.diagnostics, "{how}");
            assert_same_classes(&pooled, &in_order, &how);
        }
    }
    in_order
}

/// Wasm keeps every lowered file and emits the program once. The files are checked and lowered
/// on the pool and kept in source order, so the program is the same bytes.
// PLATFORM-SPECIFIC: the Wasm backend's whole-program emission.
#[test]
fn a_wasm_program_is_the_same_on_any_number_of_threads() {
    for target in krusty_wasm::WasmTarget::ALL {
        let program =
            assert_whole_program_is_the_same_on_any_number_of_threads(target.name(), |files| {
                compile_wasm(DEFAULTS_MODULE, target, files)
            });
        assert_eq!(program.diagnostics, "", "{}", target.name());
        assert!(
            program
                .classes
                .iter()
                .any(|(name, _)| name.ends_with(".wasm")),
            "{}",
            target.name()
        );
    }
}

/// A failing module emits no Wasm program and reports each file's errors in source order.
// PLATFORM-SPECIFIC: the Wasm backend's whole-program emission.
#[test]
fn a_failing_wasm_program_reports_the_same_diagnostics_on_any_number_of_threads() {
    for target in krusty_wasm::WasmTarget::ALL {
        let failed =
            assert_whole_program_is_the_same_on_any_number_of_threads(target.name(), |files| {
                compile_wasm(FAILING_MODULE, target, files)
            });
        assert_eq!(
            failed.diagnostics,
            failing_module_diagnostics(),
            "{}",
            target.name()
        );
        assert!(failed.classes.is_empty(), "{}", target.name());
    }
}

/// Native keeps every lowered file the same way and emits one object per file.
// PLATFORM-SPECIFIC: the Native backend's whole-program emission.
#[test]
fn a_native_program_is_the_same_on_any_number_of_threads() {
    let Some(in_order) = compile_native(DEFAULTS_MODULE, Files::InOrder) else {
        return;
    };
    assert_eq!(in_order.diagnostics, "");
    assert!(!in_order.classes.is_empty());
    assert_whole_program_is_the_same_on_any_number_of_threads("Native", |files| {
        compile_native(DEFAULTS_MODULE, files).expect("the Native stdlib opened once already")
    });
    let failed = assert_whole_program_is_the_same_on_any_number_of_threads("Native", |files| {
        compile_native(FAILING_MODULE, files).expect("the Native stdlib opened once already")
    });
    assert_eq!(failed.diagnostics, failing_module_diagnostics());
    assert!(failed.classes.is_empty());
}

/// `-Xbackend-threads` is kotlinc's count of threads for independent work. A value kotlinc
/// refuses is refused with the same status and words, and a count it accepts changes nothing
/// about what the command line writes.
#[test]
fn the_thread_count_argument_is_read_as_kotlinc_reads_it() {
    let dir = common::scratch_dir().expect("allocate a scratch directory");
    for (name, text) in MODULE {
        std::fs::write(dir.join(name), text).expect("write a source");
    }
    let arguments = |output: &str, threads: &str| {
        let mut arguments: Vec<String> = MODULE
            .iter()
            .map(|(name, _)| dir.join(name).to_string_lossy().into_owned())
            .collect();
        arguments.extend([
            format!("-Xbackend-threads={threads}"),
            "-d".to_string(),
            dir.join(output).to_string_lossy().into_owned(),
        ]);
        arguments
    };
    let krusty = |output: &str, threads: &str| {
        std::process::Command::new(common::krusty_binary())
            .args(arguments(output, threads))
            .output()
            .expect("run krusty")
    };

    for refused in ["many", "-1"] {
        let (code, stderr) =
            common::kotlinc_server::kotlinc_compile_unrecorded(&arguments("refused", refused))
                .expect("the reference kotlinc is available");
        assert_eq!(code, 1, "kotlinc with {refused}: {stderr}");
        common::assert_same_cli_diagnostic_stream(
            &krusty("refused", refused),
            code,
            &stderr,
            &dir,
            &[refused],
        );
    }

    let classes = |output: &str| {
        let mut classes = Vec::new();
        let mut pending = vec![dir.join(output)];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).expect("read the output") {
                let path = entry.expect("read an output entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let name = path
                        .strip_prefix(dir.join(output))
                        .expect("an output file is under the output directory")
                        .to_string_lossy()
                        .into_owned();
                    classes.push((name, std::fs::read(&path).expect("read an output file")));
                }
            }
        }
        classes.sort();
        classes
    };
    for (output, threads) in [("one", "1"), ("three", "3"), ("cores", "0")] {
        let ran = krusty(output, threads);
        assert_eq!(
            (
                ran.status.code(),
                String::from_utf8_lossy(&ran.stderr).into_owned()
            ),
            (Some(0), String::new()),
            "-Xbackend-threads={threads}"
        );
    }
    let one = classes("one");
    assert!(!one.is_empty());
    assert_eq!(classes("three"), one);
    assert_eq!(classes("cores"), one);
}
