//! Helpers used only by the product e2e binary.
//!
//! The conformance binary shares the lower-level harness in `common`, but must not compile these
//! unrelated resolver/reference-toolchain helpers and then suppress their dead-code warnings.

use krusty::compilation_target::CompilationTarget;
use std::path::PathBuf;
use std::process::Command;

use super::common_core as common;
use super::common_core::{compiler_errors, error_blocks, render_errors};
use super::reference_box_support::{kotlinc_box_files_result_with_classpath, kotlinc_box_result};
use super::reference_compiler_support::{kotlinc_paths_result, write_fixture_sources};
use super::target_diagnostics_support::front_end_diagnostics_located_for;
use krusty::features::Session;

/// [`common::compile_in_process`] with selected classpath entries treated as Kotlin friend modules
/// (kotlinc `-Xfriend-paths`), as a test source set compiles against its main output.
pub fn compile_in_process_with_friend_paths(
    src: &str,
    stem: &str,
    cp_jars: &[PathBuf],
    friend_paths: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Option<Vec<(String, Vec<u8>)>> {
    let mut paths = cp_jars.to_vec();
    paths.extend(jdk_modules.map(std::path::Path::to_path_buf));
    let cp = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new_with_friend_paths(
        paths,
        friend_paths.to_vec(),
    ));
    let report = common::compile_in_process_report_with_classpath(src, stem, cp);
    (!report.has_errors && !report.classes.is_empty()).then_some(report.classes)
}

/// Compile with an internal metadata stamp (`[X, Y, 0]`; `None` keeps the default). This is not
/// `-language-version`. It lives in the e2e-only helper so the conformance binary does not compile
/// an unused entry point.
pub fn compile_in_process_files_metadata_version(
    sources: &[(&str, &str)],
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
    metadata_version: Option<[i32; 3]>,
) -> Option<Vec<(String, Vec<u8>)>> {
    common::source_set_compile::compile(
        sources,
        cp_jars,
        jdk_modules,
        None,
        metadata_version,
        &krusty::language_settings::LanguageSettings::from_environment(),
    )
}

/// Compile with finalized standard language/API settings and an independently selected internal
/// metadata stamp. Keeping the inputs separate lets tests prove that source-language features do
/// not get reconstructed from an output-format version.
pub fn compile_in_process_files_language_settings(
    sources: &[(&str, &str)],
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
    language_settings: &krusty::language_settings::LanguageSettings,
    metadata_version: Option<[i32; 3]>,
) -> Option<Vec<(String, Vec<u8>)>> {
    common::source_set_compile::compile(
        sources,
        cp_jars,
        jdk_modules,
        None,
        metadata_version,
        language_settings,
    )
}

/// Compile a multiplatform JVM module whose first `common` sources are common (dependsOn)
/// sources, as kotlinc's `-Xmulti-platform -Xcommon-sources=…` names them.
pub fn compile_in_process_files_common(
    sources: &[(&str, &str)],
    common: usize,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Option<Vec<(String, Vec<u8>)>> {
    common::source_set_compile::compile_source_set(
        sources,
        common,
        cp_jars,
        jdk_modules,
        None,
        None,
        &krusty::language_settings::LanguageSettings::from_environment(),
    )
}

/// The complete diagnostics of an in-process compile of `src`, in emission order.
pub fn compile_in_process_diagnostics(
    src: &str,
    stem: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Vec<String> {
    common::compile_in_process_report(src, stem, cp_jars, jdk_modules).diagnostics
}

/// Capture common IR at the real backend boundary. Tests that inspect or deliberately mutate IR
/// use this backend instead of reconstructing semantics from the retained inspection AST.
pub fn capture_common_ir(
    src: &str,
    stem: &str,
    platform: Box<dyn krusty::libraries::SemanticPlatform>,
) -> (Vec<krusty::ir::IrFile>, Vec<String>) {
    #[derive(Clone)]
    struct CaptureBackend(std::sync::Arc<std::sync::Mutex<Vec<krusty::ir::IrFile>>>);

    impl krusty::compiler::Backend for CaptureBackend {
        type State = ();

        fn compilation_target(&self) -> krusty::compilation_target::CompilationTarget {
            CompilationTarget::Jvm
        }

        fn lower_ir_file(
            &self,
            file: krusty::compiler::CheckedIrFile<'_>,
            _state: &mut Self::State,
            _diags: &mut krusty::diag::DiagSink,
        ) -> Vec<krusty::compiler::Artifact> {
            self.0.lock().unwrap().push(file.ir);
            Vec::new()
        }

        fn finalize(
            &self,
            _state: Self::State,
            _module_name: &str,
        ) -> Vec<krusty::compiler::Artifact> {
            Vec::new()
        }
    }

    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let backend = CaptureBackend(captured.clone());
    let report = common::emit_in_process(src, stem, platform, &backend);
    let files = std::mem::take(&mut *captured.lock().unwrap());
    (files, report.diagnostics)
}

/// Start `main_class` in its own `java` process with `arguments` as raw bytes and `input` on its
/// standard input, and wait for it. The persistent runners cannot do this: a program's arguments and
/// standard input belong to its process, and theirs carry the runner protocol. The locale is UTF-8
/// so the launcher decodes the arguments as UTF-8, and the environment is otherwise empty, so
/// nothing the host exports (a `JAVA_TOOL_OPTIONS` banner) reaches the program's output. `None` when
/// no JDK is there.
pub fn run_jvm_main(
    classpath: &[PathBuf],
    main_class: &str,
    arguments: &[&std::ffi::OsStr],
    input: &[u8],
) -> Option<std::process::Output> {
    use std::io::Write as _;

    let java = std::path::Path::new(&common::java_home()).join("bin/java");
    if !java.is_file() {
        return None;
    }
    let classpath = std::env::join_paths(classpath).expect("build the class path");
    let mut child = Command::new(java)
        .env_clear()
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .arg("-cp")
        .arg(classpath)
        .arg(main_class)
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    // Written on its own thread: a program may print before it has read all of its input.
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let output = child.wait_with_output().ok()?;
    writer.join().expect("the input writer");
    Some(output)
}

const NATIVE_SYS_HEADER: &str = include_str!("../../crates/krusty-native/runtime/krusty_sys.h");
const NATIVE_RUNTIME_HEADER: &str = include_str!("../../crates/krusty-native/runtime/krusty_rt.h");

/// The runtime's syscall surface, for tests that pin the native concurrency contract.
pub fn native_sys_header() -> &'static str {
    NATIVE_SYS_HEADER
}

/// Materialize the two public runtime headers beside a C integration-test driver.
pub fn write_native_runtime_headers(directory: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(directory.join("krusty_sys.h"), NATIVE_SYS_HEADER)?;
    std::fs::write(directory.join("krusty_rt.h"), NATIVE_RUNTIME_HEADER)
}

/// The analysis a Native compilation of `sources` (`(stem, text)`) starts from: the semantic
/// platform and language settings every Native test compiles with, and the file stems in order.
/// `None` when this build has no selected Native stdlib to analyze against.
pub fn native_analysis(
    sources: &[(&str, &str)],
    release: Option<krusty::kotlin_version::KotlinVersion>,
    module_name: &str,
    diags: &mut krusty::diag::DiagSink,
) -> Option<(krusty::frontend::StreamingSourceSetAnalysis, Vec<String>)> {
    analyze_natively(sources, &[], false, release, module_name, diags)
}

/// Analyze `sources` for the Native target under `release`, or under the environment's reference
/// release when `None`. A release only modeled, not yet a supported reference, is chosen here.
fn analyze_natively(
    sources: &[(&str, &str)],
    libraries: &[std::path::PathBuf],
    plugins: bool,
    release: Option<krusty::kotlin_version::KotlinVersion>,
    module_name: &str,
    diags: &mut krusty::diag::DiagSink,
) -> Option<(krusty::frontend::StreamingSourceSetAnalysis, Vec<String>)> {
    let inputs = common::native_backend::native_library_inputs(libraries)?;
    let libraries = krusty::klib_libraries::KlibLibraries::open(&inputs)
        .expect("open selected Native analysis KLIBs");
    Some(common::native_backend::analyze_with_native_libraries(
        sources,
        libraries,
        plugins,
        release,
        module_name,
        diags,
    ))
}

/// Compile `sources` with the native code generator into one object per file, or say why there
/// are none.
pub fn native_objects(
    sources: &[(&str, &str)],
    target: krusty_native::NativeTarget,
    release: Option<krusty::kotlin_version::KotlinVersion>,
) -> Result<Vec<Vec<u8>>, common::native_backend::NativeBox> {
    common::native_backend::compile_native_sources(sources, target, release)
        .map(|compilation| compilation.into_parts().0)
}

/// `native_analysis` of a build applying every compiler plugin krusty ships, with their
/// `libraries` (the plugins' Native runtime KLIBs) after the selected Native stdlib.
pub fn native_analysis_with_plugins(
    sources: &[(&str, &str)],
    libraries: &[std::path::PathBuf],
    module_name: &str,
    diags: &mut krusty::diag::DiagSink,
) -> Option<(krusty::frontend::StreamingSourceSetAnalysis, Vec<String>)> {
    analyze_natively(sources, libraries, true, None, module_name, diags)
}

/// A positive front-end coverage test upgraded to true e2e: the source must be checker-clean, the
/// backend must emit it (a lowering/emit bail is a failure, not a skip), and when it declares
/// `fun box()`, running it must return "OK". This belongs in the e2e-only helper module so the
/// conformance target does not compile an unused helper or require a dead-code suppression.
pub fn expect_true_e2e(tag: &str, src: &str, extra_cp: &[PathBuf]) {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let mut cp = extra_cp.to_vec();
    cp.push(stdlib);
    let diagnostics = common::front_end_diagnostics(src, &cp, Some(jdk.as_path()));
    assert!(
        diagnostics.is_empty(),
        "{tag}: expected a checker-clean source, got: {diagnostics:?}"
    );
    let Some(classes) = common::compile_in_process(src, "Main", &cp, Some(jdk.as_path())) else {
        panic!("{tag}: the front end accepted the source but the backend bailed on emitting it");
    };
    if let Some(box_class) = common::find_box_class(&classes) {
        let out = common::run_box(&classes, &box_class, &cp)
            .unwrap_or_else(|| panic!("{tag}: emitted classes but the box() run failed to start"));
        assert!(
            !out.trim().starts_with("ERROR:"),
            "{tag}: box() threw: {out}"
        );
        // Only fixtures written for the convention are held to it; some upgraded checker tests
        // intentionally return a domain value such as `RED`.
        if src.contains("\"OK\"") {
            assert_eq!(out.trim(), "OK", "{tag}: box() returned {out:?}");
        }
    }
}

/// Assert that both compilers REJECT the fixture with the identical diagnostic set: same count, and
/// the same file, line, column, message and order.
///
/// A nonzero-exit assertion is not enough on its own — it passes when krusty rejects the fixture for
/// an unrelated reason, which is exactly how a "both compilers agree" claim goes stale.
pub fn expect_identical_rejection(result: &CompilerDiagnosticResult, tag: &str) {
    let stdout_errors = compiler_errors(&result.krusty_stdout);
    let krusty = compiler_errors(&result.krusty_stderr);
    let reference = compiler_errors(&result.reference_stderr);
    assert_eq!(
        result.reference_code, 1,
        "{tag}: kotlinc exited {} rather than rejecting the fixture: {}",
        result.reference_code, result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 1,
        "{tag}: krusty exited {} rather than rejecting the fixture: {}{}",
        result.krusty_code, result.krusty_stdout, result.krusty_stderr
    );
    assert_eq!(
        stdout_errors,
        [],
        "{tag}: krusty emitted errors on stdout instead of stderr"
    );
    assert!(
        !reference.is_empty(),
        "{tag}: kotlinc rejected without a parseable diagnostic: {}",
        result.reference_stderr
    );
    assert_eq!(
        krusty, reference,
        "{tag}: diagnostics differ.\nkrusty:    {krusty:#?}\nkotlinc:   {reference:#?}"
    );
}

/// Compare CLI diagnostics in their original emission order, including module diagnostics,
/// source excerpts, and carets. Only the scratch path differs.
pub fn assert_same_cli_diagnostic_stream(
    krusty: &std::process::Output,
    reference_code: i32,
    reference_stderr: &str,
    scratch: &std::path::Path,
    arguments: &[&str],
) {
    let actual = normalize_cli_diagnostic_stream(&String::from_utf8_lossy(&krusty.stderr), scratch);
    let reference = normalize_cli_diagnostic_stream(reference_stderr, scratch);
    assert_eq!(
        (krusty.status.code(), actual.as_str()),
        (Some(reference_code), reference.as_str()),
        "{arguments:?}"
    );
}

/// Compare the complete compiler stream independently of how the fixture path was written.
pub(super) fn normalize_cli_diagnostic_stream(stderr: &str, scratch: &std::path::Path) -> String {
    let cwd = std::env::current_dir().expect("compiler fixture working directory");
    let absolute = cwd.join(scratch);
    let relative = absolute
        .strip_prefix(&cwd)
        .ok()
        .filter(|path| !path.as_os_str().is_empty());
    let stderr = stderr
        .replace("\r\n", "\n")
        .replace(absolute.to_string_lossy().as_ref(), "<work>");
    match relative {
        Some(path) => stderr.replace(path.to_string_lossy().as_ref(), "<work>"),
        None => stderr,
    }
}

#[test]
fn cli_diagnostic_stream_accepts_both_forms_of_the_fixture_path() {
    let scratch = std::path::Path::new("target/scratch/diagnostic-normalization");
    let absolute = std::env::current_dir().unwrap().join(scratch);
    let diagnostic =
        "/Case.kt:4:21: warning: diagnostic text\nfun bad() = call()\n            ^^^^\n";
    let expected = format!("<work>{diagnostic}");
    assert_eq!(
        normalize_cli_diagnostic_stream(&format!("{}{diagnostic}", scratch.display()), scratch),
        expected
    );
    assert_eq!(
        normalize_cli_diagnostic_stream(&format!("{}{diagnostic}", absolute.display()), &absolute),
        expected
    );
    assert_eq!(
        normalize_cli_diagnostic_stream(&format!("{}{diagnostic}", absolute.display()), scratch),
        expected
    );
    assert_eq!(
        normalize_cli_diagnostic_stream(&format!("{}{diagnostic}", scratch.display()), &absolute),
        expected
    );
}

pub struct CompilerDiagnosticResult {
    pub krusty_code: i32,
    pub krusty_stdout: String,
    pub krusty_stderr: String,
    pub reference_code: i32,
    pub reference_stderr: String,
    scratch: PathBuf,
}

impl CompilerDiagnosticResult {
    /// Compare both diagnostic streams, including source excerpts, carets, and emission order.
    pub fn assert_identical_stderr(&self, fixture: &str) {
        assert_eq!(
            normalize_cli_diagnostic_stream(&self.krusty_stderr, &self.scratch),
            normalize_cli_diagnostic_stream(&self.reference_stderr, &self.scratch),
            "{fixture}"
        );
    }
}

/// Compile named sources with krusty and kotlinc and retain their diagnostic streams.
///
/// Krusty runs in-process, sharing the classpath index, unless the caller passes extra compiler
/// flags. Those flags still go to the `krusty` CLI.
pub fn compiler_diagnostics(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
) -> CompilerDiagnosticResult {
    compiler_diagnostics_with_reference_args(sources, classpath, &[])
}

/// Compile named sources with krusty and kotlinc, forwarding explicit language arguments only to
/// kotlinc. Krusty reads the equivalent `// LANGUAGE:` directives from each source fixture and
/// runs in-process.
pub fn compiler_diagnostics_with_reference_args(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
    reference_extra_args: &[String],
) -> CompilerDiagnosticResult {
    compiler_diagnostics_with_args(sources, classpath, &[], &[], reference_extra_args)
}

/// Compile named sources with krusty and kotlinc, handing both the same `shared_args` — switches a
/// build passes every compiler alike, such as `-Xplugin`. Shared flags select the `krusty` CLI.
pub fn compiler_diagnostics_with_shared_args(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
    shared_args: &[String],
) -> CompilerDiagnosticResult {
    compiler_diagnostics_with_args(sources, classpath, &[], shared_args, shared_args)
}

/// Compile named sources with selected classpath entries treated as friend modules by both
/// compilers. This is the diagnostic counterpart of [`compile_in_process_with_friend_paths`].
pub fn compiler_diagnostics_with_friend_paths(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
    friend_paths: &[PathBuf],
) -> CompilerDiagnosticResult {
    let friends = std::env::join_paths(friend_paths)
        .expect("build compiler-diagnostic friend paths")
        .to_string_lossy()
        .into_owned();
    let reference_args = [format!("-Xfriend-paths={friends}")];
    compiler_diagnostics_with_args(sources, classpath, friend_paths, &[], &reference_args)
}

fn compiler_diagnostics_with_args(
    sources: &[(&str, &str)],
    classpath: &[PathBuf],
    friend_paths: &[PathBuf],
    krusty_extra_args: &[String],
    reference_extra_args: &[String],
) -> CompilerDiagnosticResult {
    let work = common::scratch_dir().expect("cannot allocate compiler-diagnostic fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let source_texts = sources
        .iter()
        .map(|(_, source)| (*source).to_string())
        .collect::<Vec<_>>();
    let joined_classpath = (!classpath.is_empty())
        .then(|| std::env::join_paths(classpath).expect("build compiler-diagnostic classpath"));
    let krusty_out = work.join("krusty-out");

    // Extra flags select a CLI shape (plugins, `-jvm-default`, language overrides). The default
    // invocation is the production pipeline in-process: a process per snippet rebuilt the stdlib
    // and JDK indexes, and that startup dominated the diagnostic suites.
    let (krusty_code, krusty_stdout, krusty_stderr) = if krusty_extra_args.is_empty() {
        krusty_cli_diagnostics_in_process(
            &source_paths,
            &source_texts,
            classpath,
            friend_paths,
            &krusty_out,
        )
    } else {
        let mut krusty = Command::new(common::krusty_binary());
        krusty.args(["-d", krusty_out.to_str().expect("UTF-8 output path")]);
        if let Some(classpath) = &joined_classpath {
            krusty.arg("-cp").arg(classpath);
        }
        krusty.args(krusty_extra_args);
        krusty.args(&source_paths);
        let krusty = krusty.output().expect("run krusty diagnostic fixture");
        (
            krusty.status.code().unwrap_or_else(|| {
                panic!(
                    "krusty diagnostic fixture terminated by signal: status={:?}, sources={source_paths:?}",
                    krusty.status
                )
            }),
            String::from_utf8_lossy(&krusty.stdout).into_owned(),
            String::from_utf8_lossy(&krusty.stderr).into_owned(),
        )
    };

    let mut reference_args = joined_classpath
        .map(|classpath| vec!["-cp".to_string(), classpath.to_string_lossy().into_owned()])
        .unwrap_or_default();
    reference_args.extend_from_slice(reference_extra_args);
    let (reference_code, reference_stderr) =
        kotlinc_paths_result(&source_paths, &work.join("reference-out"), &reference_args);
    let result = CompilerDiagnosticResult {
        krusty_code,
        krusty_stdout,
        krusty_stderr,
        reference_code,
        reference_stderr,
        scratch: work.clone(),
    };
    let _ = std::fs::remove_dir_all(work);
    result
}

/// The default `krusty` CLI compile, inside this process. A compile builds a classpath of its own with
/// [`common::fresh_classpath`], and the rendered streams match the CLI: located diagnostics on
/// stderr, `ok: emitted …` on stdout, and a non-zero status when the compile has errors.
fn krusty_cli_diagnostics_in_process(
    source_paths: &[PathBuf],
    source_texts: &[String],
    explicit_classpath: &[PathBuf],
    friend_paths: &[PathBuf],
    dest: &std::path::Path,
) -> (i32, String, String) {
    use krusty::diag::{DiagSink, Severity};
    use krusty::frontend::PlatformProvider;
    use krusty::jvm::classpath::Classpath;
    use krusty::jvm::jvm_libraries::JvmLibraries;
    use krusty::language_settings::LanguageSettings;
    use krusty::source::SourceInput;

    let mut jars = explicit_classpath.to_vec();
    let Some(stdlib) = krusty::jvm::kotlin_stdlib_jar() else {
        return (
            1,
            String::new(),
            "krusty: cannot locate kotlin-stdlib.jar; configure a Kotlin distribution or pass -no-stdlib\n"
                .to_string(),
        );
    };
    if !jars.iter().any(|path| path == &stdlib) {
        jars.push(stdlib);
    }
    let Some(reflect) = krusty::jvm::kotlin_dist_jar("kotlin-reflect.jar") else {
        return (
            1,
            String::new(),
            "krusty: cannot locate kotlin-reflect.jar in the selected Kotlin distribution; pass -no-reflect to disable it\n"
                .to_string(),
        );
    };
    if !jars.iter().any(|path| path == &reflect) {
        jars.push(reflect);
    }
    let jdk = common::jdk_modules();
    let jdk_arg = (!jars.iter().any(|path| path == &jdk)).then_some(jdk.as_path());
    let settings = LanguageSettings::from_environment();
    let mut diags = DiagSink::new();
    let stems = source_paths
        .iter()
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("File")
                .to_string()
        })
        .collect::<Vec<_>>();
    let inputs = source_paths
        .iter()
        .zip(source_texts)
        .zip(&stems)
        .map(|((path, source), stem)| {
            SourceInput::new(
                krusty::source::kind(path).expect("fixture source must have a known extension"),
                source.as_str(),
            )
            .with_file_stem(stem)
        })
        .collect::<Vec<_>>();
    let outputs = common::on_compiler_thread(|| {
        let cp = if friend_paths.is_empty() {
            common::fresh_classpath(&jars, jdk_arg)
        } else {
            let mut paths = jars.clone();
            paths.extend(jdk_arg.map(std::path::Path::to_path_buf));
            std::sync::Arc::new(Classpath::new_with_friend_paths(
                paths,
                friend_paths.to_vec(),
            ))
        };
        let libraries = JvmLibraries::new(cp.clone())
            .map(|libraries| libraries.with_api_version(settings.api_version));
        let analysis = krusty::frontend::analyze_source_set_streaming(
            &inputs,
            PlatformProvider::jvm(libraries),
            &Session::new(settings.features.clone(), "main"),
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp)
            .with_annotations_in_metadata(settings.features.has("AnnotationsInMetadata"))
            .with_pre_release_metadata(settings.features.is_pre_release())
            .with_metadata_version(Some(settings.language_version.metadata_version()));
        krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
    });
    let rendered_files = source_paths
        .iter()
        .zip(source_texts)
        .map(|(path, source)| {
            (
                path.to_str().expect("fixture path is UTF-8"),
                source.as_str(),
            )
        })
        .collect::<Vec<_>>();
    if diags.has_errors() {
        diags
            .diags
            .retain(|diagnostic| diagnostic.severity == Severity::Error);
        diags
            .module_diagnostics
            .retain(|diagnostic| diagnostic.severity == Severity::Error);
        return (
            1,
            String::new(),
            diags.render_all(&rendered_files, krusty::diag::DiagnosticNames::Hidden),
        );
    }
    let emitted = outputs
        .iter()
        .filter(|(path, _)| path.ends_with(".class"))
        .count();
    (
        0,
        format!(
            "ok: emitted {emitted} class file(s) to {}\n",
            dest.display()
        ),
        diags.render_all(&rendered_files, krusty::diag::DiagnosticNames::Hidden),
    )
}

/// Language settings at `language`, with `features` set, under the Kotlin release the harness runs
/// this lane under: what a compilation of the lane gets. A test names only what it varies.
pub fn lane_language_settings(
    language: krusty::language_version::LanguageVersion,
    features: &[krusty::features::FeatureSetting],
) -> krusty::language_settings::LanguageSettings {
    krusty::language_settings::LanguageSettings::for_release(
        krusty::kotlin_version::environment_release(),
        language,
        None,
        features,
    )
    .unwrap_or_else(|error| panic!("language {language} settings: {error:?}"))
}

/// The language features at `language` and `api` under the lane's Kotlin release.
pub fn lane_features(
    language: krusty::language_version::LanguageVersion,
    api: krusty::language_version::LanguageVersion,
) -> krusty::features::LangFeatures {
    krusty::features::LangFeatures::for_release(
        krusty::kotlin_version::environment_release(),
        language,
        api,
    )
}

/// What the lane's compiler stamps on a KLIB compiled at `language`.
pub fn lane_klib_stamp(
    language: krusty::language_version::LanguageVersion,
) -> krusty::klib::write::KlibStamp {
    krusty::klib::write::KlibStamp::new(krusty::kotlin_version::environment_release(), language)
}

/// The file name of the lane release's standard library jar in a Maven repository.
pub fn lane_stdlib_jar_name() -> String {
    format!(
        "kotlin-stdlib-{}.jar",
        krusty::kotlin_version::environment_release()
    )
}

/// The command-line flag that selects the lane's Kotlin release explicitly.
pub fn lane_reference_version_flag() -> String {
    format!(
        "-Xkotlin-reference-version={}",
        krusty::kotlin_version::environment_release()
    )
}

/// The expectation the target reference version reads from `rows`, each recorded at the release
/// where it changes ([`krusty::kotlin_version::ReleaseRecords`]): the newest row at or below the
/// target.
pub fn for_reference<T: Copy>(rows: &[(krusty::kotlin_version::KotlinVersion, T)]) -> T {
    let target = krusty::kotlin_version::environment_release();
    rows.iter()
        .rev()
        .find(|(release, _)| *release <= target)
        .map(|&(_, row)| row)
        .unwrap_or_else(|| panic!("no expectation recorded at or below kotlinc {target}"))
}

/// Every error kotlinc reports for named sources, as `file:line:column: message` in emission
/// order. The kotlinc invocation cache keys this observation by the exact compiler and arguments.
pub fn reference_error_ledger(sources: &[(&str, &str)], extra_args: &[String]) -> Vec<String> {
    let work = common::scratch_dir().expect("cannot allocate reference-compiler fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let (_, stderr) = kotlinc_paths_result(&source_paths, &work.join("out"), extra_args);
    let _ = std::fs::remove_dir_all(work);
    render_errors(&stderr)
}

/// Require krusty to report exactly kotlinc's errors for a single `Main.kt` and require kotlinc to
/// accept `source`: the ledger is empty.
pub fn assert_accepted_like_kotlinc(source: &str) {
    let reference_args = common::language_directives::kotlinc_args(source);
    assert_sources_accepted_like_kotlinc(&[("Main.kt", source)], &reference_args);
}

/// Require kotlinc to accept `sources` and krusty to report exactly kotlinc's (empty) ledger.
pub fn assert_sources_accepted_like_kotlinc(sources: &[(&str, &str)], reference_args: &[String]) {
    let expected = reference_error_ledger(sources, reference_args);
    assert_eq!(
        krusty_error_ledger_with_args(sources, reference_args),
        expected,
        "krusty's ledger against kotlinc {}",
        krusty::kotlin_version::environment_release()
    );
    assert!(
        expected.is_empty(),
        "kotlinc {} accepts the fixture",
        krusty::kotlin_version::environment_release()
    );
}

/// Krusty's error ledger with the standard language/API settings from the reference invocation.
/// Language-feature directives remain source-owned; only standard version inputs are forwarded.
pub fn krusty_error_ledger_with_args(
    sources: &[(&str, &str)],
    reference_args: &[String],
) -> Vec<String> {
    let work = common::scratch_dir().expect("cannot allocate compiler-diagnostic fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let output = Command::new(common::krusty_binary())
        .arg("-d")
        .arg(work.join("krusty-out"))
        .arg("-no-reflect")
        .args(standard_version_args(reference_args))
        .args(&source_paths)
        .output()
        .expect("run krusty diagnostic fixture");
    let _ = std::fs::remove_dir_all(work);
    render_errors(&String::from_utf8_lossy(&output.stderr))
}

/// Assert krusty's CLI reports exactly kotlinc's error ledger for `sources`. The binary invocation
/// cache includes the exact compiler and effective language/API arguments. Standard version
/// settings go to both compilers; Krusty reads other language-feature directives from the sources.
pub fn assert_errors_match_kotlinc(sources: &[(&str, &str)], reference_args: &[String]) {
    let expected = reference_error_ledger(sources, reference_args);
    assert!(!expected.is_empty(), "kotlinc reported no error");
    assert_eq!(
        krusty_error_ledger_with_args(sources, reference_args),
        expected,
        "krusty's ledger against kotlinc {}",
        krusty::kotlin_version::environment_release()
    );
}

/// Every error kotlinc reports for named sources with its complete message, flattened: each
/// error's `file:line:column: first line`, then each further message line as `| line`. kotlinc's
/// trailing source-line and caret excerpt is not part of the message.
pub fn reference_error_blocks(sources: &[(&str, &str)], extra_args: &[String]) -> Vec<String> {
    let work = common::scratch_dir().expect("cannot allocate reference-compiler fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let (_, stderr) = kotlinc_paths_result(&source_paths, &work.join("out"), extra_args);
    let _ = std::fs::remove_dir_all(work);
    error_blocks(&stderr, true)
}

/// Krusty's error blocks with the standard language/API settings from the reference invocation.
pub fn krusty_error_blocks_with_args(
    sources: &[(&str, &str)],
    reference_args: &[String],
) -> Vec<String> {
    krusty_error_blocks_with_classpath(sources, reference_args, None)
}

/// [`krusty_error_blocks_with_args`] reading `library` from the classpath.
fn krusty_error_blocks_with_classpath(
    sources: &[(&str, &str)],
    reference_args: &[String],
    library: Option<&std::path::Path>,
) -> Vec<String> {
    let work = common::scratch_dir().expect("cannot allocate compiler-diagnostic fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let mut command = Command::new(common::krusty_binary());
    command
        .arg("-d")
        .arg(work.join("krusty-out"))
        .arg("-no-reflect");
    if let Some(library) = library {
        command.arg("-classpath").arg(library);
    }
    let output = command
        .args(standard_version_args(reference_args))
        .args(&source_paths)
        .output()
        .expect("run krusty diagnostic fixture");
    let _ = std::fs::remove_dir_all(work);
    error_blocks(&String::from_utf8_lossy(&output.stderr), true)
}

/// The expected diagnostic when a written initializer has the wrong type. The columns name
/// the source positions used by Kotlin 2.4 and by Kotlin 2.5 and later, respectively.
pub fn expected_initializer_type_mismatch(
    file: &str,
    line: u32,
    [legacy_column, stable_column]: [u32; 2],
    expected: &str,
    actual: &str,
) -> String {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let column = if environment_release() >= KotlinVersion::V2_5_0 {
        stable_column
    } else {
        legacy_column
    };
    format!("{file}:{line}:{column}: initializer type mismatch: expected '{expected}', actual '{actual}'.")
}

/// Assert krusty's CLI reports exactly kotlinc's errors for `sources`, complete multi-line
/// messages included.
pub fn assert_error_blocks_match_kotlinc(sources: &[(&str, &str)], reference_args: &[String]) {
    let expected = reference_error_blocks(sources, reference_args);
    assert!(!expected.is_empty(), "kotlinc reported no error");
    assert_eq!(
        krusty_error_blocks_with_args(sources, reference_args),
        expected,
        "krusty's complete errors against kotlinc {}",
        krusty::kotlin_version::environment_release()
    );
}

/// Assert krusty's CLI reports exactly kotlinc's errors for `sources` with diagnostic names
/// rendered (`[NAME] message`), so the name, message and position of every error must match.
pub fn assert_named_error_blocks_match_kotlinc(sources: &[(&str, &str)]) {
    assert_error_blocks_match_kotlinc(sources, &[RENDER_DIAGNOSTIC_NAMES.to_string()]);
}

const RENDER_DIAGNOSTIC_NAMES: &str = "-Xrender-internal-diagnostic-names";

/// Both compilers accept `sources` compiled against `library`, a dependency jar from the reference
/// compiler: a wrong rejection of a program that uses library declarations fails here.
pub fn assert_accepted_like_kotlinc_against(sources: &[(&str, &str)], library: &std::path::Path) {
    let reference_args = vec!["-cp".to_string(), library.to_string_lossy().into_owned()];
    assert!(
        reference_error_blocks(sources, &reference_args).is_empty(),
        "kotlinc {} accepts the fixture",
        krusty::kotlin_version::environment_release()
    );
    assert_eq!(
        krusty_error_blocks_with_classpath(sources, &[], Some(library)),
        Vec::<String>::new(),
        "krusty rejects what kotlinc {} accepts with a library dependency",
        krusty::kotlin_version::environment_release()
    );
}

/// [`assert_error_blocks_match_kotlinc`] for sources that consume `library`, a dependency
/// directory both compilers read from the classpath.
pub fn assert_error_blocks_match_kotlinc_against(
    sources: &[(&str, &str)],
    library: &std::path::Path,
) {
    let reference_args = vec!["-cp".to_string(), library.to_string_lossy().into_owned()];
    let expected = reference_error_blocks(sources, &reference_args);
    assert!(!expected.is_empty(), "kotlinc reported no error");
    assert_eq!(
        krusty_error_blocks_with_classpath(sources, &[], Some(library)),
        expected,
        "krusty's complete errors against kotlinc {} with a library dependency",
        krusty::kotlin_version::environment_release()
    );
}

/// Extract the standard version options from a kotlinc argument list. Other reference-only flags
/// stay out of the Krusty process; source `// LANGUAGE:` directives already supply their equivalent.
/// The rendering of diagnostic names is not reference-only: both compilers print it.
fn standard_version_args(arguments: &[String]) -> Vec<String> {
    let mut selected = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-language-version" | "-api-version" => {
                let value = arguments
                    .get(index + 1)
                    .unwrap_or_else(|| panic!("{} has no value", arguments[index]));
                selected.push(arguments[index].clone());
                selected.push(value.clone());
                index += 2;
            }
            RENDER_DIAGNOSTIC_NAMES => {
                selected.push(RENDER_DIAGNOSTIC_NAMES.to_string());
                index += 1;
            }
            _ => index += 1,
        }
    }
    selected
}

/// Assert the frontend reports exactly the messages kotlinc reports for `source` compiled against
/// the stdlib.
pub fn assert_messages_match_kotlinc(source: &str) {
    let expected = reference_error_messages("Main", source);
    assert!(!expected.is_empty(), "kotlinc reported no error");
    assert_eq!(
        front_end_diagnostics_with_stdlib(source),
        expected,
        "krusty's messages against kotlinc {}",
        krusty::kotlin_version::environment_release()
    );
}

/// The messages alone of every error kotlinc reports for one source compiled against the stdlib:
/// the shape [`front_end_diagnostics_with_stdlib`] returns for krusty.
pub fn reference_error_messages(tag: &str, source: &str) -> Vec<String> {
    reference_error_messages_files(&[(&format!("{tag}.kt"), source)])
}

/// [`reference_error_messages`] for several named sources compiled together.
pub fn reference_error_messages_files(sources: &[(&str, &str)]) -> Vec<String> {
    let work = common::scratch_dir().expect("cannot allocate reference-compiler fixture");
    let source_paths = write_fixture_sources(&work, sources);
    let (_, stderr) = kotlinc_paths_result(&source_paths, &work.join("out"), &[]);
    let _ = std::fs::remove_dir_all(work);
    compiler_errors(&stderr)
        .into_iter()
        .map(|error| error.message)
        .collect()
}

/// Run the shared frontend against the provisioned Kotlin stdlib and JDK.
pub fn front_end_diagnostics_with_stdlib(source: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(source, std::slice::from_ref(&stdlib), Some(jdk.as_path()))
}

/// Run source-kind-aware inputs through the production frontend. Scripts are intentionally not sent
/// to the batch backend, but their parser/checker diagnostics still need the same semantic platform.
pub fn front_end_diagnostics_inputs(
    inputs: &[krusty::frontend::SourceInput<'_>],
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Vec<String> {
    let mut diagnostics = krusty::diag::DiagSink::new();
    common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(cp_jars, jdk_modules);
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp).expect("JVM provider initialization"),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            inputs,
            common::with_native_plugins(CompilationTarget::Jvm, platform),
            &Session::from(krusty::features::LangFeatures::from_environment()),
            |_, _| {},
            &mut diagnostics,
        );
        let _ = krusty::compiler::check_frontend_only(analysis, &mut diagnostics);
    });
    diagnostics
        .diags
        .iter()
        .map(|diagnostic| {
            diagnostic
                .message(krusty::diag::DiagnosticNames::Hidden)
                .into_owned()
        })
        .collect()
}

/// Run one source-kind-aware input through the production frontend and render its complete located
/// diagnostics without asking a backend to emit a source kind (such as a script) it does not own.
pub fn front_end_named_input_result(
    filename: &str,
    input: krusty::frontend::SourceInput<'_>,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> (i32, String) {
    let source = input.text;
    let mut diagnostics = krusty::diag::DiagSink::new();
    common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(cp_jars, jdk_modules);
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp).expect("JVM provider initialization"),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &[input],
            common::with_native_plugins(CompilationTarget::Jvm, platform),
            &Session::from(krusty::features::LangFeatures::from_environment()),
            |_, _| {},
            &mut diagnostics,
        );
        let _ = krusty::compiler::check_frontend_only(analysis, &mut diagnostics);
    });
    let code = if diagnostics.has_errors() { 1 } else { 0 };
    (
        code,
        diagnostics.render_all(&[(filename, source)], krusty::diag::DiagnosticNames::Hidden),
    )
}

/// Assert one Kotlin language feature's gate against the reference compiler.
pub fn assert_language_feature_gate(source: &str, feature: &str) {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();

    for (enabled, expectation) in [(false, "reject"), (true, "accept")] {
        let sign = if enabled { '+' } else { '-' };
        let (reference_code, reference_stderr) = kotlinc_source_result_with_args(
            if enabled {
                "FeatureEnabled"
            } else {
                "FeatureDisabled"
            },
            source,
            &[format!("-XXLanguage:{sign}{feature}")],
        );
        let source = format!("// LANGUAGE: {sign}{feature}\n{source}");
        let diagnostics = common::front_end_diagnostics(
            &source,
            std::slice::from_ref(&stdlib),
            Some(jdk.as_path()),
        );
        let reference_accepted = reference_code == 0;
        let krusty_accepted = diagnostics.is_empty();
        assert_eq!(
            reference_accepted, enabled,
            "kotlinc should {expectation} {sign}{feature}: {reference_stderr}"
        );
        assert_eq!(
            krusty_accepted, reference_accepted,
            "krusty differs for {sign}{feature}: {diagnostics:?}"
        );
    }
}

/// Compile and invoke one synchronously completing suspend function through the JVM continuation ABI.
pub fn expect_suspend_result(tag: &str, main: &str, call: &str, expected: &str) {
    expect_suspend_result_with_classpath(tag, main, call, expected, Vec::new());
}

/// The dependency variant of [`expect_suspend_result`].
pub fn expect_suspend_result_against_ref(
    tag: &str,
    lib_src: &str,
    main: &str,
    call: &str,
    expected: &str,
) {
    let library = common::compile_lib_ref(tag, lib_src).expect("reference compiler unavailable");
    expect_suspend_result_with_classpath(tag, main, call, expected, vec![library]);
}

fn expect_suspend_result_with_classpath(
    tag: &str,
    main: &str,
    call: &str,
    expected: &str,
    mut classpath: Vec<PathBuf>,
) {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let dir = std::env::temp_dir().join(format!("krusty_suspend_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create suspend test directory");
    classpath.push(stdlib);
    common::compile_to_dir(main, "Main", &classpath, Some(jdk.as_path()), &dir).unwrap_or_else(
        || {
            let diagnostics =
                common::front_end_diagnostics(main, &classpath, Some(jdk.as_path()));
            let backend =
                common::backend_outcome_in_process(main, "Main", &classpath, Some(jdk.as_path()));
            panic!(
                "{tag}: failed to compile suspend caller; diagnostics: {diagnostics:?}; backend: {backend:?}"
            )
        },
    );
    let driver = format!(
        "import kotlin.coroutines.*;\n\
         public class M {{\n\
           public static void main(String[] args) {{\n\
             Continuation<Object> continuation = new Continuation<Object>() {{\n\
               public CoroutineContext getContext() {{ return EmptyCoroutineContext.INSTANCE; }}\n\
               public void resumeWith(Object result) {{ }}\n\
             }};\n\
             Object result = MainKt.{call};\n\
             System.out.println(String.valueOf(result));\n\
           }}\n\
         }}\n"
    );
    let driver_path = dir.join("M.java");
    std::fs::write(&driver_path, driver).expect("write suspend test driver");
    let runtime_classpath = std::env::join_paths(
        std::iter::once(dir.as_path()).chain(classpath.iter().map(PathBuf::as_path)),
    )
    .expect("build suspend classpath");
    let output = common::javac_run(
        driver_path.to_str().expect("UTF-8 driver path"),
        runtime_classpath.to_str().expect("UTF-8 classpath"),
        dir.to_str().expect("UTF-8 output path"),
        "M",
    )
    .unwrap_or_else(|| panic!("{tag}: failed to run suspend caller"));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.trim(), expected, "{tag}");
}

/// Check against the Kotlin stdlib and inspect the checker handoff while its storage is alive.
pub fn inspect_checker_with_stdlib<T: Send>(
    main: &str,
    inspect: impl FnOnce(
            &krusty::ast::File,
            &krusty::frontend::FrontendTypeInfo,
            &krusty::frontend::FrontendSymbols,
        ) -> T
        + Send,
) -> (Vec<String>, T) {
    let stdlib = common::stdlib_jar();
    let mut classpath = vec![stdlib];
    classpath.push(common::jdk_modules());
    common::inspect_checker_with_classpath(main, classpath, inspect)
}

/// Compile one in-memory fixture with the persistent reference compiler harness.
pub fn kotlinc_source_result(tag: &str, source: &str) -> (i32, String) {
    kotlinc_source_result_with_args(tag, source, &[])
}

/// Require the native backend's answer for `source` to be the one kotlinc's own run of it gives.
pub fn expect_native_box_as_kotlinc(source: &str, stem: &str) {
    let expected = kotlinc_box_result(source);
    common::expect_native_box(source, stem, &expected);
}

/// Run the same `box()` fixture with kotlinc and krusty and require the exact same successful
/// result. The explicit `OK` assertion prevents an identically wrong failure string from making a
/// differential test pass.
pub fn expect_box_same_as_kotlinc(source: &str, stem: &str) {
    let reference = kotlinc_box_result(source);
    assert_eq!(reference, "OK", "{stem}: kotlinc fixture must succeed");
    assert_eq!(
        common::expect_box_run_with_stdlib(source, stem),
        reference,
        "{stem}: krusty and kotlinc box results differ",
    );
}

/// Compile and run one `box()` fixture with both compilers under the same command-line switches.
/// This is the differential path for backend strategies that the in-process compiler API does not
/// expose, such as class-based lambda and SAM conversion.
pub fn expect_box_same_as_kotlinc_with_args(source: &str, stem: &str, shared_args: &[&str]) {
    let work = common::scratch_dir().expect("cannot allocate argument-bearing runtime fixture");
    let source_paths = write_fixture_sources(&work, &[("Main.kt", source)]);
    let krusty_output = work.join("krusty-out");
    let reference_output = work.join("reference-out");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output directory");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();

    let krusty = Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output path")])
        .arg("-no-reflect")
        .args(shared_args)
        .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib path")])
        .args(&source_paths)
        .output()
        .expect("run krusty runtime fixture");
    assert!(
        krusty.status.success(),
        "{stem}: krusty rejected shared-argument fixture: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );

    let mut reference_args = shared_args
        .iter()
        .map(|argument| (*argument).to_string())
        .collect::<Vec<_>>();
    reference_args.extend([
        "-classpath".to_string(),
        stdlib.to_string_lossy().into_owned(),
    ]);
    let (reference_code, reference_stderr) =
        kotlinc_paths_result(&source_paths, &reference_output, &reference_args);
    assert_eq!(
        reference_code, 0,
        "{stem}: kotlinc rejected shared-argument fixture: {reference_stderr}"
    );

    let reference = common::run_box(
        &[],
        "MainKt",
        &[reference_output, stdlib.clone(), jdk.clone()],
    )
    .expect("run kotlinc shared-argument fixture");
    assert_eq!(reference, "OK", "{stem}: kotlinc fixture must succeed");
    let krusty = common::run_box(&[], "MainKt", &[krusty_output, stdlib, jdk])
        .expect("run krusty shared-argument fixture");
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(krusty, reference, "{stem}: compiler box results differ");
}

/// One class compiled from the same multi-file module by both compilers.
pub struct ModuleClassPair {
    pub kotlinc: Vec<u8>,
    pub krusty: Vec<u8>,
}

impl ModuleClassPair {
    /// Compile `sources` as ONE module with kotlinc and with krusty, and take `class` from each.
    /// Either compiler rejecting the fixture, or not emitting the class, fails the test.
    pub fn compile(sources: &[(&str, &str)], class: &str) -> Self {
        Self::compile_with_classpath(sources, &[], class)
    }

    /// [`Self::compile`] with both compilers reading the same extra `classpath` entries (such as a
    /// javac-compiled fixture library).
    pub fn compile_with_classpath(
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        class: &str,
    ) -> Self {
        let work = common::scratch_dir().expect("cannot allocate module comparison fixture");
        let source_paths = write_fixture_sources(&work, sources);
        let output = work.join("out");
        let reference_args = if classpath.is_empty() {
            Vec::new()
        } else {
            vec![
                "-cp".to_string(),
                std::env::join_paths(classpath)
                    .expect("classpath entries join")
                    .to_string_lossy()
                    .into_owned(),
            ]
        };
        let (code, diagnostics) = kotlinc_paths_result(&source_paths, &output, &reference_args);
        assert_eq!(code, 0, "kotlinc rejected module fixture: {diagnostics}");
        let kotlinc = std::fs::read(output.join(format!("{class}.class")))
            .unwrap_or_else(|_| panic!("kotlinc did not emit {class}"));
        let _ = std::fs::remove_dir_all(work);
        let mut krusty_classpath = vec![common::stdlib_jar()];
        krusty_classpath.extend_from_slice(classpath);
        let jdk = common::jdk_modules();
        let classes =
            common::compile_in_process_files(sources, &krusty_classpath, Some(jdk.as_path()))
                .expect("krusty rejected module fixture");
        let krusty = classes
            .into_iter()
            .find_map(|(name, bytes)| (name == class).then_some(bytes))
            .unwrap_or_else(|| panic!("krusty did not emit {class}"));
        ModuleClassPair { kotlinc, krusty }
    }

    /// `method`'s disassembled instructions from each side (`kotlinc`, `krusty`), with constant-pool
    /// indices masked but the symbolic owner/name/descriptor of every referenced member kept: two
    /// pools interned in different orders describe the same code, while a different call target is
    /// a different program.
    pub fn method_code(&self, class: &str, method: &str) -> (String, String) {
        let disassemble = |bytes: &[u8]| {
            let work = common::scratch_dir().expect("cannot allocate disassembly fixture");
            let path = work.join(format!("{}.class", class.replace('/', "_")));
            std::fs::write(&path, bytes).expect("write class for disassembly");
            let text =
                common::javap(&["-c", "-p", &path.to_string_lossy()]).expect("javap unavailable");
            let _ = std::fs::remove_dir_all(work);
            method_instructions(&text, method)
                .unwrap_or_else(|| panic!("{class} has no method {method}"))
        };
        (disassemble(&self.kotlinc), disassemble(&self.krusty))
    }
}

/// The instruction lines of the first method whose declaration names `method`, with `#N` pool
/// references masked. javap spells the static initializer `<clinit>` as `static {};`.
fn method_instructions(disassembly: &str, method: &str) -> Option<String> {
    let mut lines = disassembly.lines().map(str::trim);
    lines.find(|line| {
        if method == "<clinit>" {
            return *line == "static {};";
        }
        line.split('(')
            .next()
            .and_then(|head| head.split_whitespace().last())
            == Some(method)
    })?;
    let mut body = String::new();
    for line in lines.skip_while(|line| *line != "Code:").skip(1) {
        if line.is_empty() || line == "}" {
            break;
        }
        let masked = line
            .split_whitespace()
            .map(|token| match token.strip_prefix('#') {
                Some(rest) if rest.trim_end_matches(',').parse::<u32>().is_ok() => "#N",
                _ => token,
            })
            .collect::<Vec<_>>()
            .join(" ");
        body.push_str(&masked);
        body.push('\n');
    }
    (!body.is_empty()).then_some(body)
}

/// Compile named in-memory fixtures with kotlinc and run `box()` from `main_class` on the shared JVM.
pub fn kotlinc_box_files_result(sources: &[(&str, &str)], main_class: &str) -> String {
    kotlinc_box_files_result_with_classpath(sources, main_class, &[])
}

/// Compile one named source with kotlinc. Unlike [`kotlinc_source_result`], this preserves a caller
/// supplied extension so frontend-only Kotlin script diagnostics can be compared directly.
pub fn kotlinc_named_source_result(filename: &str, source: &str) -> (i32, String) {
    kotlinc_named_source_result_with_args(filename, source, &[])
}

/// [`kotlinc_named_source_result`] with caller-supplied reference-compiler arguments.
pub fn kotlinc_named_source_result_with_args(
    filename: &str,
    source: &str,
    extra_args: &[String],
) -> (i32, String) {
    let work = common::scratch_dir().expect("cannot allocate reference-compiler fixture");
    let source_paths = write_fixture_sources(&work, &[(filename, source)]);
    let result = kotlinc_paths_result(&source_paths, &work.join("out"), extra_args);
    let _ = std::fs::remove_dir_all(work);
    result
}

/// Compile one in-memory fixture with extra reference-compiler arguments.
pub fn kotlinc_source_result_with_args(
    tag: &str,
    source: &str,
    extra_args: &[String],
) -> (i32, String) {
    let work = common::scratch_dir().expect("cannot allocate reference-compiler fixture");
    let source_name = format!("{tag}.kt");
    let source_paths = write_fixture_sources(&work, &[(source_name.as_str(), source)]);
    let output = work.join("out");
    let result = kotlinc_paths_result(&source_paths, &output, extra_args);
    let _ = std::fs::remove_dir_all(work);
    result
}

/// Front-end diagnostics rendered as `line:col: severity: message`, in emission order.
///
/// A diagnostic's position is part of its contract, so a test that pins the message alone cannot
/// tell a correctly anchored diagnostic from one reported against the wrong declaration.
pub fn front_end_diagnostics_located(
    src: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Vec<String> {
    front_end_diagnostics_located_for(CompilationTarget::Jvm, src, cp_jars, jdk_modules)
}

/// Every file below `dir`, by its path relative to `dir`, with its bytes, sorted. A missing
/// directory is an empty output.
pub fn output_tree(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("compiler output entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(dir)
                    .expect("a file below the output root")
                    .to_string_lossy()
                    .into_owned();
                found.push((name, std::fs::read(&path).expect("read an output file")));
            }
        }
    }
    found.sort();
    found
}
