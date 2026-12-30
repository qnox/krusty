//! How the box conformance lanes compile a corpus case with krusty, in process: the directive-
//! selected command line of each unit, the per-thread classpath reuse, and the case topologies
//! (single source, `// FILE:` sets with Java, and `// MODULE:` builds). The JVM box lane runs the
//! classes this emits; the diagnostics lanes ask whether a compilation reports errors and, through
//! [`recording_diagnostics`], which diagnostics it reports where.

use krusty::plugins::registry::ModuleIrHost;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use krusty::diag::{DiagSink, DiagnosticKind, DiagnosticName, Severity, Span};
use krusty::jvm::classpath::Classpath;
use krusty::jvm::classreader::parse_class;

use krusty::conformance::split_modules;

use super::box_byte_score;
use super::box_plugin_host;
use super::box_reference_classes;
use super::common;
use krusty::features::Session;

/// Time spent compiling single-source cases (ns, accumulated across all files and threads).
pub(super) static T_EMIT: AtomicU64 = AtomicU64::new(0);

/// A refused command line as the driver reports it: the messages and the exit status.
#[derive(Debug)]
pub(super) struct CommandLineRefusal {
    pub messages: Vec<String>,
    pub status: i32,
}

impl CommandLineRefusal {
    /// A refusal the driver ends with exit status 1, as kotlinc's `COMPILATION_ERROR`.
    fn exiting_1(messages: Vec<String>) -> Self {
        Self {
            messages,
            status: 1,
        }
    }
}

/// Why krusty compiled a case to no classes.
#[derive(Debug)]
pub(super) enum CompileFailure {
    /// krusty reported errors: their messages, in the order it reported them, and the complete
    /// rendered report of every diagnostic.
    Rejected { errors: Vec<String>, report: String },
    /// krusty refused the command line the case selects before reading a source: its messages, in
    /// the order it reported them, as kotlinc's `error: <message>` lines, and the exit status the
    /// driver ends with.
    CommandLineRefused(CommandLineRefusal),
    /// The harness could not set up or finish the compilation: a command line krusty refuses, a
    /// `// MODULE:` shape it cannot split, javac refusing the case's Java, or a scratch write.
    Harness(String),
}

pub(super) type Compiled<T> = Result<T, CompileFailure>;

fn harness(reason: impl Into<String>) -> CompileFailure {
    CompileFailure::Harness(reason.into())
}

/// The classes one krusty compilation of `module` from `inputs` (named by `stems`, in the same
/// order) emitted, or the errors it reported.
fn emitted(
    outputs: Vec<(String, Vec<u8>)>,
    module: &str,
    inputs: &[krusty::source::SourceInput<'_>],
    stems: &[String],
    diags: &DiagSink,
) -> Compiled<Vec<(String, Vec<u8>)>> {
    record_reported(inputs, diags);
    if diags.has_errors() {
        return Err(CompileFailure::Rejected {
            errors: diags
                .diags
                .iter()
                .filter(|diagnostic| diagnostic.severity == krusty::diag::Severity::Error)
                .map(|diagnostic| diagnostic.msg.clone())
                .collect(),
            report: crate::common::source_set_compile::compiler_diagnostics::render_rejection(
                module,
                inputs
                    .iter()
                    .zip(stems)
                    .map(|(input, stem)| (input.kind, stem.as_str(), input.text)),
                diags,
            )
            .unwrap_or_default(),
        });
    }
    Ok(outputs
        .into_iter()
        .filter_map(|(path, bytes)| {
            path.strip_suffix(".class")
                .map(|internal| (internal.to_string(), bytes))
        })
        .collect())
}

/// One source file a recorded compilation compiled, with the diagnostics krusty reported in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReportedFile {
    /// The file's text exactly as krusty compiled it, which the spans index.
    pub(super) text: String,
    pub(super) diagnostics: Vec<ReportedDiagnostic>,
}

/// A located diagnostic as krusty reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReportedDiagnostic {
    pub(super) name: Option<DiagnosticName>,
    pub(super) severity: Severity,
    pub(super) kind: DiagnosticKind,
    pub(super) span: Span,
}

thread_local! {
    /// The files and diagnostics of the compilations [`recording_diagnostics`] is observing.
    static REPORTED: std::cell::RefCell<Option<Vec<ReportedFile>>> = const { std::cell::RefCell::new(None) };
}

/// Run `compile` and return, beside its result, every file each of its krusty compilations
/// compiled and the diagnostics reported in it, in compilation order: every module of a
/// `// MODULE:` build, whether it compiled or was rejected.
pub(super) fn recording_diagnostics<T>(compile: impl FnOnce() -> T) -> (T, Vec<ReportedFile>) {
    /// Ends the recording even when `compile` panics, so the next case starts unobserved.
    struct Recording;
    impl Drop for Recording {
        fn drop(&mut self) {
            REPORTED.with(|reported| reported.borrow_mut().take());
        }
    }
    REPORTED.with(|reported| *reported.borrow_mut() = Some(Vec::new()));
    let recording = Recording;
    let result = compile();
    let files = REPORTED.with(|reported| reported.borrow_mut().take().unwrap_or_default());
    drop(recording);
    (result, files)
}

fn record_reported(inputs: &[krusty::source::SourceInput<'_>], diags: &DiagSink) {
    REPORTED.with(|reported| {
        let mut reported = reported.borrow_mut();
        let Some(files) = reported.as_mut() else {
            return;
        };
        files.extend(inputs.iter().enumerate().map(|(index, input)| {
            ReportedFile {
                text: input.text.to_string(),
                diagnostics: diags
                    .diags
                    .iter()
                    .filter(|diagnostic| diagnostic.file as usize == index)
                    .map(|diagnostic| ReportedDiagnostic {
                        name: diagnostic.name,
                        severity: diagnostic.severity,
                        kind: diagnostic.kind,
                        span: diagnostic.span,
                    })
                    .collect(),
            }
        }));
    });
}

thread_local! {
    /// Stable jar/jimage classpaths reused per rayon thread. Module and javac scratch directories are
    /// deliberately excluded: their unique paths would retain one complete `Classpath` per corpus case
    /// after the directory was deleted, eventually reducing signature collection to swap-bound work.
    static CP_CACHE: std::cell::RefCell<std::collections::HashMap<Vec<std::path::PathBuf>, std::sync::Arc<Classpath>>>
        = std::cell::RefCell::new(std::collections::HashMap::new());
}

fn classpath_paths_are_cacheable(paths: &[PathBuf]) -> bool {
    paths.iter().all(|path| path.is_file())
}

fn harness_classpath(paths: Vec<PathBuf>) -> std::sync::Arc<Classpath> {
    if !classpath_paths_are_cacheable(&paths) {
        return std::sync::Arc::new(Classpath::new(paths));
    }
    CP_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(paths.clone())
            .or_insert_with(|| std::sync::Arc::new(Classpath::new(paths)))
            .clone()
    })
}

fn harness_classpath_with_friends(
    paths: Vec<PathBuf>,
    friend_paths: Vec<PathBuf>,
) -> std::sync::Arc<Classpath> {
    if friend_paths.is_empty() {
        harness_classpath(paths)
    } else {
        std::sync::Arc::new(Classpath::new_with_friend_paths(paths, friend_paths))
    }
}

/// The classpath one compile runs against. A case without dependency classes shares the
/// thread-cached classpath, which only the library caches behind it warm. A case with them gets a
/// classpath of its own with the classes installed, so the overlay never reaches the shared
/// instance and nothing has to be cleared afterwards. Passing the classes this way (instead of a
/// scratch directory on the classpath) keeps the entry set all-files, so the library caches and the
/// composed package tree are reused: a classpath over them costs milliseconds.
fn compilation_classpath(
    paths: Vec<PathBuf>,
    friend_paths: &[PathBuf],
    classes: &[(String, Vec<u8>)],
) -> std::sync::Arc<Classpath> {
    if classes.is_empty() {
        return harness_classpath_with_friends(paths, friend_paths.to_vec());
    }
    let classpath = if friend_paths.is_empty() {
        Classpath::new(paths)
    } else {
        Classpath::new_with_friend_paths(paths, friend_paths.to_vec())
    };
    classpath.set_stub_overlay(classes.to_vec());
    std::sync::Arc::new(classpath)
}

/// The command line krusty compiles one unit of `case` under: the directive arguments the reference
/// compile of the same unit receives ([`krusty::conformance::unit_compiler_configuration`]).
/// Ordinary arguments pass through krusty's compatible CLI; exact levels additionally use the
/// harness's typed configuration channel, which also carries historical levels. `Err` carries every
/// refusal, in order.
pub(super) fn unit_options<'a>(
    case: &str,
    unit: impl IntoIterator<Item = &'a str>,
) -> Result<krusty_cli::cli::Options, String> {
    command_line(case, unit).map_err(|failure| match failure {
        CompileFailure::CommandLineRefused(refusal) => refusal.messages.join("\n"),
        CompileFailure::Harness(reason) => reason,
        CompileFailure::Rejected { report, .. } => report,
    })
}

/// [`unit_options`], telling a command line krusty refuses
/// ([`CompileFailure::CommandLineRefused`]) from a case the harness cannot configure.
fn command_line<'a>(
    case: &str,
    unit: impl IntoIterator<Item = &'a str>,
) -> Compiled<krusty_cli::cli::Options> {
    let configuration =
        krusty::conformance::unit_compiler_configuration(case, unit).map_err(harness)?;
    let mut arguments = configuration.arguments.clone();
    for payload in case
        .lines()
        .filter_map(|line| line.trim().strip_prefix(PLUGIN_ARGS))
    {
        arguments.extend(payload.split_whitespace().map(str::to_string));
    }
    let mut options = krusty_cli::cli::parse(arguments);
    let refusals: Vec<String> = options
        .argument_errors
        .iter()
        .chain(&options.errors)
        .cloned()
        .collect();
    if !refusals.is_empty() {
        return Err(CompileFailure::CommandLineRefused(CommandLineRefusal {
            messages: refusals,
            status: options.refusal_exit_status(),
        }));
    }
    let configuration_errors: Vec<String> = options
        .configuration_errors
        .iter()
        .chain(&options.retired_version_error)
        .cloned()
        .collect();
    if !configuration_errors.is_empty() {
        return Err(CompileFailure::CommandLineRefused(
            CommandLineRefusal::exiting_1(configuration_errors),
        ));
    }
    options.inline_scopes_numbers = configuration.inline_scopes_numbers;
    options.actualizes_past_frontend_errors = configuration.actualizes_past_frontend_errors;
    if configuration.language_version.is_some() || configuration.api_version.is_some() {
        let language_version = configuration
            .language_version
            .unwrap_or(options.language_settings.language_version);
        let api_version = configuration.api_version.or_else(|| {
            configuration
                .language_version
                .is_none()
                .then_some(options.language_settings.api_version)
        });
        // The command line already read the feature settings; only the levels change.
        let feature_settings = options.language_settings.feature_settings();
        options
            .override_language_versions(language_version, api_version, &feature_settings)
            .map_err(|refusal| {
                CompileFailure::CommandLineRefused(CommandLineRefusal::exiting_1(vec![refusal]))
            })?;
    }
    // The quirks the program names fixed (`// FIX_KOTLINC_DEFECTS:`) are not kotlinc arguments.
    // They apply last, since a language or API level override rebuilds the feature settings.
    let fixes = krusty::kotlin_version::QuirkFixes::from_test_directives(case).map_err(harness)?;
    options.language_settings.features = options.language_settings.features.with_fixes(fixes);
    Ok(options)
}

#[test]
fn jvm_fixtures_keep_the_cli_verdict_for_kotlin_2_language_and_api_levels() {
    let release = krusty::kotlin_version::environment_release();
    let policy = krusty::features::LanguageVersionPolicy::for_release(release).unwrap();
    for (directive, level, label) in [
        ("LANGUAGE_VERSION", "2.0", "language"),
        ("API_VERSION", "2.1", "API"),
    ] {
        let version = krusty::language_version::LanguageVersion::from_major_minor_text(level)
            .expect("fixture level");
        let status = if directive == "LANGUAGE_VERSION" {
            policy.language(version)
        } else {
            policy.api(version)
        };
        let source = format!("// {directive}: {level}\nfun box() = \"OK\"\n");
        let result = command_line(&source, [source.as_str()]);
        if status.is_some_and(|status| status.unsupported) {
            let Err(CompileFailure::CommandLineRefused(refusal)) = result else {
                panic!("Kotlin {release} refuses {directive} {level}");
            };
            assert_eq!(refusal.status, 1);
            assert_eq!(
                refusal.messages,
                [format!(
                    "{label} version {level} is no longer supported; use version {} or greater instead.",
                    policy.supported()[0]
                )]
            );
        } else {
            assert!(
                result.is_ok(),
                "Kotlin {release} accepts {directive} {level}"
            );
        }
    }
}

/// A fixture's line of arguments that load a compiler plugin no corpus describes: `-Xplugin` and
/// its `-P` options.
pub(super) const PLUGIN_ARGS: &str = "// PLUGIN_ARGS:";

/// What ends a comment line of a fixture that compiles it with every plugin jar it loads running
/// under the host, either a line of its own (`// HOSTED_PLUGINS`) or one that says something else
/// too, which adds no line to the program.
pub(super) const HOSTED_PLUGINS: &str = " HOSTED_PLUGINS";

/// `source` as the reference compiler takes it: the same program on the same lines, without the
/// harness's choice of what hosts its plugins.
pub(super) fn without_hosted_plugins(source: &str) -> String {
    source.replacen(HOSTED_PLUGINS, "", 1)
}

struct ResolvedBoxPlugins {
    native: krusty::plugins::registry::NativePlugins,
    /// The host emission runs through, when a plugin krusty does not substitute generates IR.
    host: Option<Arc<Mutex<krusty_plugin_host::Host>>>,
}

fn jvm_target_string(jvm_target_major: Option<u16>) -> String {
    match jvm_target_major {
        None | Some(52) => "1.8".to_string(),
        Some(major) => major.saturating_sub(44).to_string(),
    }
}

fn missing_plugin_jar_errors(plugins: &krusty::plugins::cli::PluginConfig) -> Vec<String> {
    let exists = |jar: &String| Path::new(jar).exists();
    let legacy = plugins
        .plugin_jars
        .iter()
        .filter(|jar| !exists(jar))
        .map(|jar| format!("plugin classpath entry points to a non-existent location: {jar}"));
    let modern = plugins
        .compiler_plugins
        .iter()
        .filter(|plugin| !plugin.classpath.iter().all(exists))
        .map(|plugin| {
            format!(
                "no plugins found in given classpath: {}",
                plugin.classpath.join(",")
            )
        });
    legacy.chain(modern).collect()
}

/// The plugin jars a fixture asks to run under the host: none with `// BUILT_IN_PLUGINS`, which
/// selects krusty's built-in version of a plugin, every one with [`HOSTED_PLUGINS`], and otherwise
/// those krusty does not substitute. The classes are compared with the ones kotlinc's plugin writes
/// either way.
fn module_ir_host<'a>(sources: impl IntoIterator<Item = &'a str>) -> ModuleIrHost {
    for line in sources.into_iter().flat_map(str::lines) {
        match line.trim() {
            "// BUILT_IN_PLUGINS" => return ModuleIrHost::Absent,
            line if line.starts_with("//") && line.ends_with(HOSTED_PLUGINS) => {
                return ModuleIrHost::EveryPlugin
            }
            _ => {}
        }
    }
    ModuleIrHost::Unsubstituted
}

/// Resolve the native and hosted compiler plugins a unit's command line requests. A harness
/// failure when a requested jar is missing or rejected.
fn resolve_box_plugins(
    options: &krusty_cli::cli::Options,
    classpath: &[std::path::PathBuf],
    module_ir_host: ModuleIrHost,
) -> Compiled<ResolvedBoxPlugins> {
    let missing = missing_plugin_jar_errors(&options.plugins);
    if !missing.is_empty() {
        return Err(harness(missing.join("\n")));
    }
    let classpath_strings = classpath
        .iter()
        .map(|entry| entry.display().to_string())
        .collect::<Vec<_>>();
    let supported = krusty::kotlin_version::KotlinVersion::supported()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let reproduced_releases = supported.iter().map(String::as_str).collect::<Vec<_>>();
    let resolved = krusty::plugins::registry::PluginRegistry::with_builtins().resolve(
        &krusty::plugins::registry::Activation {
            config: &options.plugins,
            classpath: &classpath_strings,
            module_name: &options.module_name,
            codegen_host: false,
            module_ir_host,
            reproduced_releases: &reproduced_releases,
        },
    );
    let errors = resolved
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message())
        .collect::<Vec<_>>();
    if !errors.is_empty() {
        return Err(harness(errors.join("\n")));
    }
    let hosted_options: Vec<String> = options
        .plugins
        .options
        .iter()
        .map(|opt| format!("plugin:{}:{}={}", opt.id, opt.key, opt.value))
        .collect();
    let mut native = resolved.native;
    let mut host = None;
    if !resolved.hosted_jars.is_empty() {
        let language = options.language_settings.language_version.to_string();
        let api = options.language_settings.api_version.to_string();
        let jvm_target = jvm_target_string(options.jvm_target_major);
        let (started, loaded) = box_plugin_host::start_host_with_plugins(
            krusty::kotlin_version::environment_release(),
            box_plugin_host::HostConfig {
                hosted_jars: &resolved.hosted_jars,
                plugin_options: &hosted_options,
                extra_classpath: classpath,
                module_name: &options.module_name,
                language_version: &language,
                api_version: &api,
                jvm_target: &jvm_target,
            },
        )
        .map_err(harness)?;
        native = krusty_cli::plugin_host::attach_frontend(&started, &loaded, native);
        // The frontend holds the host for what it asks; emission takes it only for IR generation.
        host = krusty_cli::plugin_host::runs_in_backend(&loaded).then_some(started);
    }
    Ok(ResolvedBoxPlugins { native, host })
}

fn emit_jvm_analysis(
    analysis: krusty::frontend::StreamingSourceSetAnalysis,
    stems: &[String],
    backend: &krusty_jvm::JvmBackend,
    plugins: &ResolvedBoxPlugins,
    diags: &mut DiagSink,
) -> Compiled<Vec<(String, Vec<u8>)>> {
    let Some(host) = &plugins.host else {
        return Ok(krusty::compiler::emit_analyzed(
            analysis, stems, backend, diags,
        ));
    };
    let paths: Vec<String> = stems.iter().map(|stem| format!("{stem}.kt")).collect();
    let mut outputs = Vec::new();
    krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
        analysis,
        stems,
        &paths,
        backend,
        &mut krusty_cli::plugin_host::HostedModuleIr(Arc::clone(host)),
        diags,
        &mut |_, artifact| outputs.push(artifact),
    );
    Ok(outputs)
}

/// The JVM library provider a unit analyzes against, at the API version its command line selects.
fn jvm_libraries(
    cp: &std::sync::Arc<Classpath>,
    options: &krusty_cli::cli::Options,
) -> krusty::jvm::jvm_libraries::JvmLibraries {
    krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
        .expect("JVM provider initialization")
        .with_api_version(options.language_settings.api_version)
}

/// The JDK installation whose bootclasspath root is `modules` (`<home>/lib/modules`), which kotlinc
/// is told as `-jdk-home` and which `-Xjdk-release` reads `lib/ct.sym` from. A root of another
/// shape (the mock JDK's `rt.jar`) names no installation.
pub(super) fn jdk_home_of(modules: &Path) -> Option<&Path> {
    Some(modules)
        .filter(|modules| modules.file_name().is_some_and(|name| name == "modules"))
        .and_then(Path::parent)
        .filter(|lib| lib.file_name().is_some_and(|name| name == "lib"))
        .and_then(Path::parent)
        .filter(|home| home.join("release").is_file())
}

fn compile_source(
    src: &str,
    stem: &str,
    cp_jars: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
    progress: &dyn Fn(&str),
) -> Compiled<Vec<(String, Vec<u8>)>> {
    let mut diags = DiagSink::new();
    let mut options = command_line(src, [src])?;
    options.jdk_home = jdk_modules.and_then(jdk_home_of).map(Path::to_path_buf);
    options.check_jdk_release().map_err(|errors| {
        CompileFailure::CommandLineRefused(CommandLineRefusal::exiting_1(
            errors.iter().map(ToString::to_string).collect(),
        ))
    })?;
    // The stdlib is on krusty's classpath only for `// WITH_STDLIB` tests — the caller passes the
    // located jar (or `None`), exactly as a drop-in `kotlinc` user supplies `-classpath`.
    // Explicit classpath: the kotlin-stdlib jar (for `// WITH_STDLIB`) plus the JDK `lib/modules`
    // jimage (the bootclasspath). The compiler never reads `JAVA_HOME` — the harness passes the
    // path, exactly as a `kotlinc -classpath` invocation would.
    let mut cp_paths: Vec<std::path::PathBuf> = cp_jars.to_vec();
    if let Some(p) = jdk_modules {
        cp_paths.push(p.to_path_buf());
    }
    // Reuse stable jar/jimage classpaths; scratch directory classpaths die with their compile.
    let resolved_plugins = resolve_box_plugins(&options, &cp_paths, module_ir_host([src]))?;
    let cp = harness_classpath(cp_paths);
    progress("two-pass FIR");
    let started = std::time::Instant::now();
    let platform = Box::new(jvm_libraries(&cp, &options));
    let inputs = [krusty::source::SourceInput::kotlin(src).with_file_stem(stem)];
    let stems = [stem.to_string()];
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(platform)
            .with_native_plugins(resolved_plugins.native.clone()),
        &Session::new(
            options.language_settings.features.clone(),
            box_reference_classes::MAIN_MODULE,
        )
        .with_actualization_past_frontend_errors(options.actualizes_past_frontend_errors),
        &mut diags,
    );
    let backend = options.jvm_backend(cp);
    let outputs = emit_jvm_analysis(analysis, &stems, &backend, &resolved_plugins, &mut diags)?;
    T_EMIT.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    emitted(
        outputs,
        box_reference_classes::MAIN_MODULE,
        &inputs,
        &stems,
        &diags,
    )
}

/// The `helpers` package source the Kotlin test infra injects into every `// WITH_COROUTINES` box test
/// (kotlinc's `TestFiles.java` adds a `CoroutineUtil.kt` whose text is
/// `TestHelperGenerator.createTextForCoroutineHelpers(checkStateMachine, checkTailCallOptimization)`).
/// This is the `false, false` variant — the box corpus uses NEITHER `CHECK_STATE_MACHINE` nor
/// `CHECK_TAIL_CALL_OPTIMIZATION` (verified: 0 files), so the state-machine/tail-call checker classes are
/// never emitted. These helpers live in `kotlin.coroutines.*` (the stdlib), NOT `kotlinx-coroutines-core`
/// — no box test imports `kotlinx.coroutines`. Compiled as an extra source file in the same module so
/// `EmptyContinuation`, `runBlocking`, `handleResultContinuation`, … resolve exactly as under kotlinc.
pub(super) const COROUTINE_HELPERS: &str = krusty::conformance::COROUTINE_HELPERS;

/// Compile a `// FILE: name.kt`-split multi-file test as ONE module: parse each block, collect global
/// signatures, populate the cross-file function→facade map (`SymbolTable.fn_facades`, like the CLI
/// driver), then type-check + lower + emit each file, returning ALL classes. Returns `None` if any file
/// uses something the IR backend can't lower (e.g. a cross-file *class* reference — only cross-file
/// top-level functions are modeled so far), so the test SKIPS rather than miscompiles.
///
/// `// WITH_COROUTINES` tests are routed here too (even single-file): the generated `helpers` source is
/// appended as an extra block, mirroring kotlinc's `CoroutineUtil.kt` injection.
pub(super) fn compile_multifile(
    src: &str,
    main_stem: &str,
    cp_jars: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Compiled<Vec<(String, Vec<u8>)>> {
    // Split on `// FILE: name.kt` markers; the text before the first marker joins the first
    // declared file, Kotlin or Java, as Kotlin's test infrastructure keeps it.
    // `.java` blocks are collected separately: javac compiles them first (in-process, via the
    // persistent JavaRunner) and their classes join krusty's classpath as an in-memory overlay,
    // mirroring how kotlinc's test infra makes Java sources visible to the Kotlin compile.
    let (mut blocks, java_blocks) = krusty::conformance::split_files(src).map_err(harness)?;
    // Single-file (no `// FILE:` markers) but routed here for coroutine-helper injection: the whole
    // source is the one main block.
    if blocks.is_empty() && java_blocks.is_empty() {
        blocks.push((main_stem.to_string(), src.to_string()));
    }
    // Mirror kotlinc: a `// WITH_COROUTINES` test gets the generated `helpers` source as an extra file.
    if krusty::conformance::directive(src, "WITH_COROUTINES") {
        let helpers =
            krusty::conformance::coroutine_sources(src, COROUTINE_HELPERS).map_err(harness)?;
        blocks.extend(helpers);
    }
    // A lone `// FILE: main.kt` block still names the file (and so its facade class), exactly as
    // kotlinc's test infra compiles it; only a source with no Kotlin at all is rejected here.
    if blocks.is_empty() {
        return Err(harness("the case has no Kotlin source"));
    }

    // Compile the Java blocks first (in-process javac, persistent JVM — no per-test spawn); krusty
    // sees the emitted classes as an overlay on the shared jar classpath, and they ride along to
    // BoxRunner's loader. When javac-first fails — the Java references Kotlin declarations, so it
    // cannot be ordered first — fall back to the KOTLIN-FIRST pipeline: signature stubs → krusty →
    // real javac.
    let mut java_classes: Vec<(String, Vec<u8>)> = Vec::new();
    let mut declared_java: Vec<(String, Vec<u8>)> = Vec::new();
    if !java_blocks.is_empty() {
        match javac_first(
            &javac_target(jdk_modules, krusty::conformance::needs_preview(src)),
            &java_blocks,
            &super::kotlin_diagnostics_jvm_conformance::javac_runtime_classpath(cp_jars),
        ) {
            Some(classes) => {
                java_classes = classes.shipped;
                declared_java = classes.declared;
            }
            None => {
                let sources = UnitSources {
                    module: box_reference_classes::MAIN_MODULE,
                    kotlin: &blocks,
                    common: 0,
                    fragments: &[],
                    java: &java_blocks,
                    compiled_java: &[],
                };
                return compile_kotlin_first(src, sources, cp_jars, jdk_modules);
            }
        }
    }

    // Case-wide directives may sit anywhere in the case, so each unit's arguments are read from
    // the whole case. The Java javac compiled still carries the unit's leading directives.
    let sources = UnitSources {
        module: box_reference_classes::MAIN_MODULE,
        kotlin: &blocks,
        common: 0,
        fragments: &[],
        java: &[],
        compiled_java: &java_blocks,
    };
    let compiled = compile_blocks_mixed(
        src,
        sources,
        cp_jars,
        &[],
        jdk_modules,
        None,
        &declared_java,
    );
    let mut out = compiled?;
    out.extend(java_classes);
    Ok(out)
}

/// A unit's Java compiled by javac before its Kotlin, read into memory (BoxRunner loads from bytes).
struct JavacFirst {
    /// The classes as kotlinc's box infrastructure's javac emits them: these ship and are scored.
    shipped: Vec<(String, Vec<u8>)>,
    /// The same Java compiled with `-parameters`: krusty's overlay. kotlinc reads the Java sources,
    /// parameter names included, and these class files carry the names the sources declare.
    declared: Vec<(String, Vec<u8>)>,
}

/// Compile `java` against `cp` ahead of the Kotlin, or `None` when javac rejects it on its own
/// (the Java references Kotlin declarations, so it cannot be ordered first).
fn javac_first(
    target: &common::JavacTarget,
    java: &[(String, String)],
    cp: &[PathBuf],
) -> Option<JavacFirst> {
    let read = |compiled: Option<common::JavacOutput>| {
        let (dir, classes) = compiled?;
        if let Some(root) = dir.parent() {
            let _ = fs::remove_dir_all(root);
        }
        Some(classes)
    };
    Some(JavacFirst {
        shipped: read(common::javac_compile_on(target, java, cp, &[], &[]))?,
        declared: read(common::javac_compile_on(
            target,
            java,
            cp,
            &[],
            &["-parameters"],
        ))?,
    })
}

/// Kotlin-first mixed compilation for a test whose Java references Kotlin declarations. Kotlin and
/// Java files enter the production frontend together, so its JVM provider publishes the Java
/// declaration headers in Pass 1. Real javac runs only after Kotlin emission and only its classes
/// ship. Header installation or javac failure means the corpus case failed to compile.
fn compile_kotlin_first(
    src: &str,
    sources: UnitSources<'_>,
    cp_jars: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
) -> Compiled<Vec<(String, Vec<u8>)>> {
    let java_blocks = sources.java;
    let kotlin_classes = compile_blocks_mixed(src, sources, cp_jars, &[], jdk_modules, None, &[])?;

    static UID: AtomicU64 = AtomicU64::new(0);
    let uid = UID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("krusty_ktfirst_{uid}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let result = (|| {
        // Real javac against krusty's output (the stubs are DISCARDED — javac must see the real
        // Kotlin classes so Java→Kotlin references type-check for real). javac reads files, so the
        // Kotlin classes are materialized, and any DIRECTORY entries of the caller's classpath
        // (module dependency dirs) stay on javac's classpath.
        let kotlindir = root.join("kotlin");
        write_classes_to_dir(&kotlin_classes, &kotlindir)?;
        let mut javac_cp =
            super::kotlin_diagnostics_jvm_conformance::javac_runtime_classpath(cp_jars);
        javac_cp.push(kotlindir);
        let (javadir, java_classes) = common::javac_compile_on(
            &javac_target(jdk_modules, krusty::conformance::needs_preview(src)),
            java_blocks,
            &javac_cp,
            &[],
            &[],
        )
        .ok_or_else(|| harness("javac rejected the Java sources against krusty's classes"))?;
        if let Some(jroot) = javadir.parent() {
            let _ = fs::remove_dir_all(jroot);
        }
        let mut out = kotlin_classes.clone();
        out.extend(java_classes);
        Ok(out)
    })();
    let _ = fs::remove_dir_all(&root);
    result
}

/// Compile a set of already-split source blocks `(stem, content)` of `case` as ONE krusty module
/// against the given classpath through the production two-pass FIR driver, returning all emitted
/// classes.
pub(super) fn compile_blocks(
    case: &str,
    blocks: &[(String, String)],
    cp_jars: &[std::path::PathBuf],
    friend_paths: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
    progress: Option<&dyn Fn(&str)>,
    overlay: &[(String, Vec<u8>)],
) -> Compiled<Vec<(String, Vec<u8>)>> {
    compile_blocks_mixed(
        case,
        UnitSources {
            module: box_reference_classes::MAIN_MODULE,
            kotlin: blocks,
            common: 0,
            fragments: &[],
            java: &[],
            compiled_java: &[],
        },
        cp_jars,
        friend_paths,
        jdk_modules,
        progress,
        overlay,
    )
}

/// One krusty compilation unit's sources. The first `common` Kotlin blocks are common (`dependsOn`)
/// sources, exactly as `krusty::conformance::module_units` orders a unit's chain.
#[derive(Clone, Copy)]
struct UnitSources<'a> {
    /// The unit's module name: kotlinc's `-module-name`, which the reference compile passes too. It
    /// names the `.kotlin_module` file, suffixes `internal` members and is recorded in `@Metadata`.
    module: &'a str,
    kotlin: &'a [(String, String)],
    common: usize,
    fragments: &'a [krusty::source::SourceFragment],
    java: &'a [(String, String)],
    /// The unit's Java sources javac already compiled: not compiler inputs, but the module's
    /// leading directives may travel with one of them, and they still configure the unit.
    compiled_java: &'a [(String, String)],
}

/// Compile one unit of `case` under the command line its directives select ([`unit_options`]).
fn compile_blocks_mixed(
    case: &str,
    sources: UnitSources<'_>,
    cp_jars: &[std::path::PathBuf],
    friend_paths: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
    progress: Option<&dyn Fn(&str)>,
    overlay: &[(String, Vec<u8>)],
) -> Compiled<Vec<(String, Vec<u8>)>> {
    let UnitSources {
        module,
        kotlin: blocks,
        common,
        fragments,
        java: java_blocks,
        compiled_java,
    } = sources;
    let report = |phase: &str| {
        if let Some(progress) = progress {
            progress(phase);
        }
    };
    // The module's leading directives travel with its first declared file, which may be Java.
    let unit = blocks
        .iter()
        .chain(java_blocks)
        .chain(compiled_java)
        .map(|(_, source)| source.as_str());
    let mut options = command_line(case, unit)?;
    options.jdk_home = jdk_modules.and_then(jdk_home_of).map(Path::to_path_buf);
    options.check_jdk_release().map_err(|errors| {
        CompileFailure::CommandLineRefused(CommandLineRefusal::exiting_1(
            errors.iter().map(ToString::to_string).collect(),
        ))
    })?;
    // A folded `dependsOn` chain is a multiplatform compilation even when the fixture does not
    // repeat the feature as a `// LANGUAGE:` directive. The common/platform source roles already
    // carry that topology into the frontend; enable the matching project feature on the exact
    // unit configuration instead of treating `expect`/`actual` as ordinary JVM source.
    if common != 0 {
        options
            .language_settings
            .features
            .enable("MultiPlatformProjects");
    }
    let mut diags = DiagSink::new();
    report("module classpath");
    let mut cp_paths: Vec<std::path::PathBuf> = cp_jars.to_vec();
    if let Some(p) = jdk_modules {
        cp_paths.push(p.to_path_buf());
    }
    let host = module_ir_host(blocks.iter().map(|(_, source)| source.as_str()));
    let resolved_plugins = resolve_box_plugins(&options, &cp_paths, host)?;
    let cp = compilation_classpath(cp_paths.clone(), friend_paths, overlay);
    report("module two-pass FIR");
    let platform = Box::new(jvm_libraries(&cp, &options));
    let stems: Vec<String> = blocks
        .iter()
        .chain(java_blocks)
        .map(|(name, _)| name.clone())
        .collect();
    let mut inputs = blocks
        .iter()
        .enumerate()
        .map(|(index, (stem, content))| {
            let input = krusty::source::SourceInput::kotlin(content).with_file_stem(stem);
            let input = match fragments.get(index) {
                Some(fragment) => input.with_fragment(*fragment),
                None => input,
            };
            if index < common {
                input.common()
            } else {
                input
            }
        })
        .collect::<Vec<_>>();
    inputs.extend(
        java_blocks
            .iter()
            .map(|(stem, content)| krusty::source::SourceInput::java(content).with_file_stem(stem)),
    );
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(platform)
            .with_native_plugins(resolved_plugins.native.clone()),
        &Session::new(options.language_settings.features.clone(), module)
            .with_actualization_past_frontend_errors(options.actualizes_past_frontend_errors),
        &mut diags,
    );
    let backend = options.jvm_backend(cp);
    let outputs = emit_jvm_analysis(analysis, &stems, &backend, &resolved_plugins, &mut diags)?;
    emitted(outputs, module, &inputs, &stems, &diags)
}

/// Write emitted `(internal_name, bytes)` classes under `dir` as `internal/name.class` (package dirs
/// created), so a later module's compile can read them off the classpath.
fn write_classes_to_dir(classes: &[(String, Vec<u8>)], dir: &Path) -> Compiled<()> {
    for (name, bytes) in classes {
        let path = dir.join(format!("{name}.class"));
        let written = match path.parent() {
            Some(parent) => fs::create_dir_all(parent).and_then(|()| fs::write(&path, bytes)),
            None => Ok(()),
        };
        written.map_err(|error| harness(format!("write {}: {error}", path.display())))?;
    }
    Ok(())
}

/// krusty's emitted classes for one box case: the flat list the JVM runner loads, plus the module
/// boundaries byte scoring pairs on. Every class is kept once in `flat`; `module_ranges` records
/// each module's contiguous half-open range into it, in emission order. A single-module topology
/// holds one range covering every class under [`box_reference_classes::MAIN_MODULE`]; a multi-module
/// build records one range per module so a class name shared by two modules stays two identities.
pub(super) struct CompiledClasses {
    pub(super) flat: Vec<(String, Vec<u8>)>,
    pub(super) module_ranges: Vec<(String, std::ops::Range<usize>)>,
}

impl CompiledClasses {
    /// Wrap a single module's flat class list (ordinary, `// FILE:`, or mixed-Java topology).
    pub(super) fn single_module(flat: Vec<(String, Vec<u8>)>) -> Self {
        let range = 0..flat.len();
        CompiledClasses {
            module_ranges: vec![(box_reference_classes::MAIN_MODULE.to_string(), range)],
            flat,
        }
    }

    /// Only the final canonical `ModuleUnit` owns the executable box entry, even if its
    /// range is empty. Dependencies remain in `flat` and their complete scoring ranges.
    pub(super) fn box_class(&self) -> Option<String> {
        let (_, range) = self.module_ranges.last()?;
        find_box_class(self.flat.get(range.clone())?)
    }

    /// The module-qualified inventory for byte scoring, keyed by `(module, internal name)`.
    pub(super) fn qualified(&self) -> box_byte_score::QualifiedClasses {
        let mut out = box_byte_score::QualifiedClasses::new();
        for (module, range) in &self.module_ranges {
            for (name, bytes) in &self.flat[range.clone()] {
                out.insert((module.clone(), name.clone()), bytes.clone());
            }
        }
        out
    }
}

/// Find the class that declares `static box()Ljava/lang/String;`.
pub(super) fn find_box_class(classes: &[(String, Vec<u8>)]) -> Option<String> {
    for (name, bytes) in classes {
        if let Ok(ci) = parse_class(bytes) {
            if ci
                .method("box", "()Ljava/lang/String;")
                .is_some_and(|m| m.is_static())
            {
                return Some(name.replace('/', "."));
            }
        }
    }
    None
}

/// Compile a `// MODULE:` test the way a Gradle multi-module build (or kotlinc's separate-compilation
/// test mode) does — but with EVERY module compiled by KRUSTY, so this also exercises krusty's own
/// `@Metadata` WRITE→READ round-trip across a real classpath boundary. Each module is compiled in
/// declaration (dependency) order against its dependency modules' EMITTED classes on the classpath; all
/// modules' classes are returned together so the persistent BoxRunner loads them in one classloader and
/// runs `box()`. `None` (SKIP) if the shape is unsupported or any module fails to lower.
pub(super) fn compile_module_test(
    src: &str,
    cp_jars: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
    progress: &dyn Fn(&str),
) -> Compiled<CompiledClasses> {
    static UID: AtomicU64 = AtomicU64::new(0);
    let mut modules = split_modules(src).ok_or_else(|| harness("unsupported // MODULE: shape"))?;
    // kotlinc's `// WITH_COROUTINES` helpers live in an implicit `support` module every module sees.
    if krusty::conformance::directive(src, "WITH_COROUTINES") {
        krusty::conformance::inject_coroutine_support(&mut modules, src, COROUTINE_HELPERS)
            .map_err(harness)?;
    }
    let uid = UID.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("krusty_modtest_{}_{uid}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let compiled = compile_module_units(src, &modules, cp_jars, jdk_modules, progress, &tmp);
    // The dependency classes were read off disk during compilation and are now all held in memory
    // (for the in-memory BoxRunner), so the scratch dir is no longer needed.
    let _ = fs::remove_dir_all(&tmp);
    compiled
}

/// Compile each unit of a `// MODULE:` build in dependency order, writing each unit's classes
/// under `tmp` for its dependents' classpath.
fn compile_module_units(
    src: &str,
    modules: &[krusty::conformance::ModuleBlock],
    cp_jars: &[std::path::PathBuf],
    jdk_modules: Option<&std::path::Path>,
    progress: &dyn Fn(&str),
    tmp: &Path,
) -> Compiled<CompiledClasses> {
    let mut dirmap: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    let mut module_ranges: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    // Build units: a `dependsOn` target compiles INTO its dependents (kotlinc's JVM MPP model — the
    // platform module and its dependsOn chain are ONE compilation), so each unit's sources already
    // carry the chain dependency-first.
    for m in &krusty::conformance::module_units(modules) {
        // Compile-time classpath = the base (stdlib/JDK) + each dependency module's emitted-class
        // dir. FRIEND deps ride the same classpath (their `internal` visibility is the friend
        // part; krusty resolves them like any dependency).
        let mut cp = cp_jars.to_vec();
        let mut friend_paths = Vec::new();
        for d in &m.deps {
            // A dependency declared out of order, or on an unbuilt module.
            let p = dirmap.get(d).ok_or_else(|| {
                harness(format!("module {}: dependency {d} was not built", m.name))
            })?;
            cp.push(p.clone());
            if m.friends.iter().any(|friend| friend == d) {
                friend_paths.push(p.clone());
            }
        }
        let (files, java_files) = (&m.files, &m.java_files);
        // Both compiler invocations see the folded `dependsOn` chain as an HMPP fragment graph.
        let fragments = m.source_memberships().map_err(harness)?;
        let kotlin_only = UnitSources {
            module: &m.name,
            kotlin: files,
            common: m.common_file_count,
            fragments: &fragments,
            java: &[],
            compiled_java: &[],
        };
        let report = |phase: &str| progress(&format!("module {}: {phase}", m.name));
        let moddir = tmp.join(&m.name);
        // A source-less unit (an empty hmpp intermediate built standalone) emits nothing; it still
        // gets a (created, empty) classpath dir so dependents resolve it.
        if files.is_empty() && java_files.is_empty() {
            fs::create_dir_all(&moddir)
                .map_err(|error| harness(format!("create {}: {error}", moddir.display())))?;
            dirmap.insert(m.name.clone(), moddir);
            continue;
        }
        // A module's `.java` sources: javac-first against the module classpath (Java referencing
        // only deps/JDK); when that fails — the Java references THIS module's Kotlin — fall back to
        // the Kotlin-first stub pipeline, exactly like the single-module path.
        let classes = if java_files.is_empty() {
            compile_blocks_mixed(
                src,
                kotlin_only,
                &cp,
                &friend_paths,
                jdk_modules,
                Some(&report),
                &[],
            )?
        } else {
            match javac_first(
                &javac_target(jdk_modules, krusty::conformance::needs_preview(src)),
                java_files,
                &super::kotlin_diagnostics_jvm_conformance::javac_runtime_classpath(&cp),
            ) {
                Some(JavacFirst {
                    shipped: java_classes,
                    declared,
                }) => {
                    // A Java-only module has no Kotlin to compile.
                    let mut kotlin = if files.is_empty() {
                        Vec::new()
                    } else {
                        // The javac classes ride the overlay (Java classes carry no Kotlin
                        // facades, so the class-lookup channels the overlay feeds suffice). The
                        // Kotlin dependency DIRS stay on the classpath: dependency-module
                        // top-level functions resolve through the package catalog, which only
                        // directory/jar entries contribute to — an overlaid dependency module
                        // loses them (measured: -95 box passes).
                        compile_blocks_mixed(
                            src,
                            UnitSources {
                                compiled_java: java_files,
                                ..kotlin_only
                            },
                            &cp,
                            &friend_paths,
                            jdk_modules,
                            None,
                            &declared,
                        )?
                    };
                    kotlin.extend(java_classes);
                    kotlin
                }
                None => compile_kotlin_first(
                    src,
                    UnitSources {
                        java: java_files,
                        ..kotlin_only
                    },
                    &cp,
                    jdk_modules,
                )?,
            }
        };
        write_classes_to_dir(&classes, &moddir)?;
        dirmap.insert(m.name.clone(), moddir);
        let start = all.len();
        all.extend(classes);
        // Byte scoring pairs by module identity, so each module's classes stay a distinct range
        // even when two modules emit the same internal class name.
        module_ranges.push((m.name.clone(), start..all.len()));
    }
    Ok(CompiledClasses {
        flat: all,
        module_ranges,
    })
}

/// The JDK a case's Java sources compile on. A case that runs on an installed JDK names it through
/// that JDK's `lib/modules`; its `release` file gives the feature release javac is told next to
/// `--enable-preview`. Every other case compiles on the harness JDK.
pub(super) fn javac_target(jdk_modules: Option<&Path>, preview: bool) -> common::JavacTarget {
    let home = jdk_modules
        .filter(|modules| modules.file_name().is_some_and(|name| name == "modules"))
        .and_then(Path::parent)
        .filter(|lib| lib.file_name().is_some_and(|name| name == "lib"))
        .and_then(Path::parent)
        .filter(|home| home.join("release").is_file());
    let Some(home) = home else {
        return common::JavacTarget {
            preview,
            ..common::JavacTarget::default()
        };
    };
    let release = fs::read_to_string(home.join("release"))
        .ok()
        .and_then(|text| {
            let version = text
                .lines()
                .find_map(|line| line.strip_prefix("JAVA_VERSION=\""))?;
            version.split(['.', '"', '-']).next()?.parse::<u32>().ok()
        });
    common::JavacTarget {
        home: Some(home.to_path_buf()),
        release,
        preview,
    }
}

/// Compile one box case with krusty through the topology its markers select: `// MODULE:` builds,
/// then `// FILE:` multi-file sets (also used for `// WITH_COROUTINES`, which needs the generated
/// `helpers` source compiled alongside it), then a single source file.
pub(super) fn compile_box_case(
    src: &str,
    stem: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&Path>,
    progress: &dyn Fn(&str),
) -> Compiled<CompiledClasses> {
    if src.contains("// MODULE:") {
        compile_module_test(src, cp_jars, jdk_modules, progress)
    } else if src.contains("// FILE:") || src.contains("// WITH_COROUTINES") {
        compile_multifile(src, stem, cp_jars, jdk_modules).map(CompiledClasses::single_module)
    } else {
        compile_source(src, stem, cp_jars, jdk_modules, progress)
            .map(CompiledClasses::single_module)
    }
}

#[test]
fn scratch_directory_classpaths_are_not_retained() {
    let manifest = PathBuf::from(krusty::toolchain::checkout_root());
    assert!(!classpath_paths_are_cacheable(std::slice::from_ref(
        &manifest
    )));
    assert!(classpath_paths_are_cacheable(
        &[manifest.join("Cargo.toml")]
    ));
}

/// One worker thread compiles many cases against its reused classpath, and each case's Java is a
/// fresh overlay. A field of the same physical shape as a previous case's (`JavaClass.X`) must read
/// this case's constant, not the one the previous case's class carried.
#[test]
fn a_reused_classpath_reads_each_overlay_class_s_own_constants() {
    let case = |java_field: &str| {
        format!(
            "// FILE: JavaClass.java\npublic class JavaClass {{\n    {java_field}\n}}\n\n\
             // FILE: main.kt\nfun read(x1: String?): String {{\n    val x: String?\n    x = x1 ?: JavaClass.X\n    return x\n}}\n"
        )
    };
    let constant = |text: &str| {
        let compiled = compile_box_case(text, "main", &[], None, &|_| {})
            .unwrap_or_else(|failure| panic!("compile:\n{text}\n{failure:?}"));
        let main = &compiled
            .flat
            .iter()
            .find(|(name, _)| name == "MainKt")
            .expect("MainKt is emitted")
            .1;
        ["previousCase", "thisCase"]
            .into_iter()
            .filter(|sentinel| {
                main.windows(sentinel.len())
                    .any(|window| window == sentinel.as_bytes())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        constant(&case("public static final String X = \"previousCase\";")),
        ["previousCase"]
    );
    assert_eq!(
        constant(&case("public static final String X = \"thisCase\";")),
        ["thisCase"]
    );
    assert_eq!(
        constant(&case("public static final String X = null;")),
        Vec::<&str>::new()
    );
}

/// `static final String X = null` is not a non-null constant, so kotlinc leaves it flexible and the
/// elvis smart-cast makes `return x` legal. On a reused classpath the field must not keep another
/// `JavaClass.X`: a previous constant freezes as an invalid property constant and the case reports
/// a diagnostic kotlinc does not.
#[test]
fn a_null_final_static_string_matches_kotlinc_after_another_java_class() {
    const KOTLIN: &str = "fun test(x1: String?): String {\n    \
        val x: String?\n    \
        x = x1 ?: JavaClass.X\n    \
        return x\n}\n";
    let source = |field: &str| {
        format!(
            "// FILE: JavaClass.java\npublic class JavaClass {{\n    {field}\n}}\n\n\
             // FILE: main.kt\n{KOTLIN}"
        )
    };
    let classpath = [common::stdlib_jar()];
    let jdk = common::jdk_modules();
    for field in [
        "public static final String X = \"previousCase\";",
        "public static final int X = 1;",
        "public static final Object X = null;",
        "public static String X = null;",
    ] {
        let _ = compile_box_case(&source(field), "main", &classpath, Some(&jdk), &|_| {});
    }
    let null_field = source("public static final String X = null;");
    let (compiled, files) = recording_diagnostics(|| {
        compile_box_case(&null_field, "main", &classpath, Some(&jdk), &|_| {})
    });
    let diagnostics = files
        .iter()
        .flat_map(|file| file.diagnostics.iter())
        .map(|diagnostic| {
            diagnostic
                .name
                .map(|name| name.as_str().to_string())
                .unwrap_or_else(|| "<unnamed>".to_string())
        })
        .collect::<Vec<_>>();
    let failure = match &compiled {
        Ok(_) => String::new(),
        Err(CompileFailure::Rejected { report, .. }) => report.clone(),
        Err(CompileFailure::CommandLineRefused(refusal)) => refusal.messages.join("\n"),
        Err(CompileFailure::Harness(reason)) => reason.clone(),
    };
    assert!(
        compiled.is_ok() && diagnostics.is_empty(),
        "reused classpath reported {diagnostics:?}\n{failure}"
    );

    let scratch = common::scratch_dir().expect("scratch directory");
    let java = scratch.join("JavaClass.java");
    let kotlin = scratch.join("main.kt");
    let output = scratch.join("out");
    std::fs::write(
        &java,
        "public class JavaClass {\n    public static final String X = null;\n}\n",
    )
    .expect("write Java");
    std::fs::write(&kotlin, KOTLIN).expect("write Kotlin");
    std::fs::create_dir_all(&output).expect("create kotlinc output");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        java.to_string_lossy().into_owned(),
        kotlin.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");
    let _ = std::fs::remove_dir_all(scratch);
    assert_eq!(
        (code, stderr.trim()),
        (0, ""),
        "kotlinc does not accept the null final field"
    );
}
