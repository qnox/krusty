//! The `codegen/box` corpus through a backend that builds a RUNNABLE program.
//!
//! The JVM lane compares class files and calls `box()` in a JVM it already has. Every other target
//! — Native, `wasm-js`, `wasm-wasi` — instead compiles a case into a program whose entry prints
//! `box()`'s answer after [`BOX_RESULT_FRAME`], runs it, and reads the answer back. What differs
//! between those targets is only how a case is compiled and started, which a [`Lane`] supplies;
//! applicability, the run with its deadline and bounded output, the verdict, the committed
//! expected-failure ratchet and the report are this file's, and are the same for all of them.
//!
//! **Skipping is recorded; miscompiling is not silently accepted.** The generic box ratchet keeps
//! committed expected-failure and not-applicable inventories for `(platform, exact Kotlin
//! version)`. A new non-pass, a stale entry, or any transition between pass/fail/not-applicable
//! fails until the reviewed inventory is updated; compiler panics are never expected.
//!
//! The harness joins `KRUSTY_KOTLIN_BOX_DIR` with owned portable regressions in one inventory.
//! Every sweep requires its provisioned corpus and lane; the separate vendored smoke test does
//! not stand in for missing sweep setup. Owned fixtures require a JVM oracle before compilation,
//! and their harness errors, panics and applicability exclusions can never be blessed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use krusty::backend::{Artifact, Backend, BOX_RESULT_FRAME};
use krusty::conformance::TestTarget;
use krusty::diag::{DiagSink, Severity};
use krusty::source::SourceInput;

use super::box_lane_klib_route::KlibRoute;
use super::box_lane_profile::{timed, Stage};
use super::box_plugin_host;
use super::box_ratchet::{self, Platform};
use super::program_deadline::{ProgramClock, ProgramDeadline};
use krusty::features::Session;

/// How long one case may run. The programs are tiny; anything near the CPU limit is a miscompiled
/// loop, and the wall limit ends one that blocks. CI machines have stopped scheduling for two
/// minutes, so the wall limit is far above that.
const RUN_DEADLINE: ProgramDeadline = ProgramDeadline {
    cpu: Duration::from_secs(10),
    wall: Duration::from_secs(600),
};

/// Retain enough trailing output for the framed verdict and diagnostics while continuously draining
/// both child pipes. A broken program may print without bound until the deadline; the harness must
/// neither deadlock nor turn that into unbounded memory/disk growth.
const OUTPUT_TAIL_LIMIT: usize = 16 * 1024 * 1024;

/// What happened to one case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `box()` printed `OK`.
    Pass,
    /// The backend declined a construct, named.
    Declined(String),
    /// The frontend rejected the source (not this backend's business), carrying what it said.
    ///
    /// The reason is kept for the same purpose a decline's is: this bucket is a thousand cases
    /// wide and opaque without it, and what is in it is core work that every backend would gain
    /// from — so it is ranked in the report rather than left as a number.
    Frontend(String),
    /// The compiler panicked. A compiler defect always fails the lane, independent of phase.
    CompilerPanic(String),
    /// The corpus case applies to the target, but this runner cannot yet construct its
    /// compilation. This is a failure in the committed ratchet, never a denominator exclusion.
    Harness(String),
    /// The upstream source explicitly excludes this lane.
    SourceExcluded(&'static str),
    /// A harness condition prevents compiling the case in this lane.
    NotApplicable(&'static str),
    /// Accepted, but the program did not run correctly.
    Failed(String),
}

impl Outcome {
    pub(super) fn is_not_applicable(&self) -> bool {
        matches!(self, Self::NotApplicable(_) | Self::SourceExcluded(_))
    }
}

/// The box lanes may compile sources that legitimately emit warnings. Only an error means the
/// frontend rejected a case; retaining this distinction lets warning-bearing programs continue to
/// target emission and execution just as an ordinary compiler invocation does.
fn first_error(diags: &DiagSink, start: usize) -> Option<&krusty::diag::Diagnostic> {
    diags
        .diags
        .iter()
        .skip(start)
        .find(|diagnostic| diagnostic.severity == Severity::Error)
}

/// One target's way of compiling and starting a case.
pub trait Lane: Sync {
    fn platform(&self) -> Platform;

    /// How the report and failures name the lane (`Native`, `wasm-js`).
    fn label(&self) -> &'static str;

    /// The infix of the lane's environment knobs: `KRUSTY_<infix>_BOX_ONLY`,
    /// `KRUSTY_<infix>_BOX_LIMIT`, `KRUSTY_<infix>_BOX_TRACE`, `KRUSTY_<infix>_CONFORMANCE_REPORT`
    /// and `KRUSTY_REQUIRE_<infix>_CONFORMANCE`.
    fn env_infix(&self) -> &'static str;

    fn test_target(&self) -> TestTarget;

    /// Why this host cannot run the lane, or `None` when it can.
    fn unavailable(&self) -> Option<String>;

    /// Which source directive puts the case outside this lane.
    fn not_applicable(&self, src: &str) -> Option<&'static str>;

    /// Why an applicable case cannot yet be constructed by this runner.
    fn harness_limitation(&self, src: &str) -> Option<&'static str>;

    /// Compile `sources` and run the program; `stem` names the case for scratch files.
    fn compile_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        sources: &[(String, String)],
        directive_source: &str,
    ) -> Outcome;

    /// Compile independently analyzed source modules and run the resulting target program.
    fn compile_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome;

    /// Compile every module but the last into a KLIB only, link the last module's program against
    /// those KLIBs with [`compile_modules_from_klibs`], and run it.
    fn compile_klib_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome;
}

pub fn ratchet_outcome(outcome: &Outcome) -> box_ratchet::Outcome {
    match outcome {
        Outcome::Pass => box_ratchet::Outcome::Pass,
        Outcome::SourceExcluded(_) => box_ratchet::Outcome::SourceExcluded {
            matches_release_source: false,
        },
        Outcome::NotApplicable(_) => box_ratchet::Outcome::NotApplicable,
        Outcome::Declined(_)
        | Outcome::Frontend(_)
        | Outcome::CompilerPanic(_)
        | Outcome::Harness(_)
        | Outcome::Failed(_) => box_ratchet::Outcome::Fail,
    }
}

fn validate_bless(bless: bool, full_run: bool, provisioned: bool, ci: bool) -> Result<(), String> {
    if !bless {
        return Ok(());
    }
    if !full_run || !provisioned {
        return Err(
            "KRUSTY_BLESS_BOX_EXPECTATIONS needs a full run over the provisioned corpus".into(),
        );
    }
    if ci {
        return Err(
            "KRUSTY_BLESS_BOX_EXPECTATIONS is refused under CI; review and update the manifests from a deliberate local run".into(),
        );
    }
    Ok(())
}

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(lane: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "krusty-{lane}-box-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct PlatformLibraries {
    semantics: Box<dyn krusty::libraries::SemanticPlatform>,
    native_imports: Vec<krusty_native::ImportLibrary>,
}

/// Target artifacts and the frozen Native library facts selected by the same compilation inputs.
pub struct CompiledProgram {
    pub artifacts: Vec<Artifact>,
    pub native_imports: Vec<krusty_native::ImportLibrary>,
}

/// Whether this host has the target's stdlib KLIB, the library kotlinc compiles that target
/// against. Native includes `kotlin.test`; Wasm adds its exact target kotlin-test KLIB as an
/// ordinary dependency.
pub fn stdlib_klib_available(target: TestTarget) -> bool {
    krusty::toolchain::kotlin_stdlib_klib(target.compilation_target()).is_some()
}

/// A fresh semantic platform for one compilation against that stdlib KLIB.
fn stdlib_platform(
    target: TestTarget,
    dependencies: &[PathBuf],
    friend_dependencies: &[PathBuf],
    directive_source: &str,
    features: &krusty::features::LangFeatures,
) -> Result<PlatformLibraries, Outcome> {
    let configuration =
        krusty::conformance::platform_compiler_configuration(directive_source, target)
            .map_err(Outcome::Harness)?;
    let api_version = configuration
        .api_version
        .or(configuration.language_version)
        .unwrap_or_else(|| features.api_version());
    let target = target.compilation_target();
    let profile = features.reference();
    let release = features.release();
    STDLIB_KLIBS.with(|opened| {
        if !dependencies.is_empty() {
            let dependencies = dependencies
                .iter()
                .map(|path| {
                    if friend_dependencies.contains(path) {
                        krusty::klib_libraries::KlibLibraryInput::friend(path.clone())
                    } else {
                        krusty::klib_libraries::KlibLibraryInput::dependency(path.clone())
                    }
                })
                .collect();
            let (libraries, native_imports) = open_klib_inputs(
                target,
                platform_inputs(target, release)?,
                dependencies,
                profile,
            )
            .unwrap_or_else(|error| panic!("opening the {target:?} dependency KLIBs: {error}"));
            return Ok(PlatformLibraries {
                semantics: Box::new(libraries.with_api_version(api_version)),
                native_imports,
            });
        }
        let mut opened = opened.borrow_mut();
        if let Some((_, _, libraries, native_imports)) = opened
            .iter()
            .find(|(platform, version, _, _)| *platform == target && *version == release)
        {
            return Ok(PlatformLibraries {
                semantics: Box::new(libraries.for_compilation().with_api_version(api_version)),
                native_imports: native_imports.clone(),
            });
        }
        let (libraries, native_imports) = open_klib_inputs(
            target,
            platform_inputs(target, release)?,
            Vec::new(),
            profile,
        )
        .unwrap_or_else(|error| panic!("opening the {target:?} stdlib KLIB: {error}"));
        let compilation = PlatformLibraries {
            semantics: Box::new(libraries.for_compilation().with_api_version(api_version)),
            native_imports: native_imports.clone(),
        };
        opened.push((target, release, libraries, native_imports));
        Ok(compilation)
    })
}

#[derive(Default)]
struct DirectivePlugins {
    native: krusty::plugins::registry::NativePlugins,
    hosted_jars: Vec<krusty::plugins::registry::HostedJar>,
    hosted_options: Vec<String>,
}

/// The compiler plugins a case's directives enable (`// WITH_ATOMICFU`, `// WITH_SERIALIZATION`,
/// `// WITH_POWER_ASSERT`) for a native or wasm case. The JVM lane selects them through its own
/// `-Xplugin` arguments. These lanes have no plugin switch, so without one the plugin's work is
/// never done: atomicfu's runtime bodies are lowered, serialization's serializers are generated,
/// and hosted module-IR plugins transform the module before backend emission.
fn directive_plugins(
    directive_source: &str,
    target: krusty::compilation_target::CompilationTarget,
) -> DirectivePlugins {
    use krusty::compilation_target::CompilationTarget;
    use krusty::plugins::cli::{
        PluginConfig, PluginOption, ATOMICFU_PLUGIN_ID, COMPOSE_PLUGIN_ID, POWER_ASSERT_PLUGIN_ID,
        SERIALIZATION_PLUGIN_ID,
    };
    use krusty::plugins::registry::{Activation, PluginRegistry};
    if matches!(target, CompilationTarget::Jvm | CompilationTarget::Js) {
        return DirectivePlugins::default();
    }
    let corpora = krusty::conformance::plugin_corpus::enabled_by(directive_source)
        .filter(|corpus| corpus.plugin_jar.is_some())
        .collect::<Vec<_>>();
    if corpora.is_empty() {
        return DirectivePlugins::default();
    }
    let mut config = PluginConfig::none();
    let mut hosted_options = Vec::new();
    for corpus in &corpora {
        let jar = corpus
            .plugin_jar()
            .unwrap_or_else(|| panic!("cannot provision the {} compiler plugin", corpus.plugin));
        config.plugin_jars.push(jar.display().to_string());
        for option in &corpus.options {
            let Some((key, value)) = option.option.split_once('=') else {
                panic!(
                    "malformed plugin option `{}` for plugin {}",
                    option.option, corpus.plugin
                );
            };
            config.options.push(PluginOption {
                id: option.plugin_id.clone(),
                key: key.to_string(),
                value: value.to_string(),
            });
            hosted_options.push(format!("plugin:{}:{}", option.plugin_id, option.option));
        }
    }
    let supported = krusty::kotlin_version::KotlinVersion::supported()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let reproduced_releases = supported.iter().map(String::as_str).collect::<Vec<_>>();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "box",
        codegen_host: false,
        // The Power-Assert cases are krusty's rewrite's; its plugin jar's own run under a host is
        // `plugin_host_compiler_e2e`'s.
        module_ir_host: !config.configures(POWER_ASSERT_PLUGIN_ID),
        reproduced_releases: &reproduced_releases,
    });
    let errors = resolved
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message())
        .collect::<Vec<_>>();
    if !errors.is_empty() {
        panic!("compiler plugins: {}", errors.join("\n"));
    }
    for corpus in &corpora {
        match corpus.plugin.as_str() {
            "atomicfu" | "serialization" | "compose" | "powerassert" => {
                let id = match corpus.plugin.as_str() {
                    "atomicfu" => ATOMICFU_PLUGIN_ID,
                    "serialization" => SERIALIZATION_PLUGIN_ID,
                    "compose" => COMPOSE_PLUGIN_ID,
                    "powerassert" => POWER_ASSERT_PLUGIN_ID,
                    _ => unreachable!(),
                };
                assert!(
                    resolved.native.plugin_ids().contains(&id),
                    "the {} compiler plugin ({id}) was not activated: {:?}",
                    corpus.plugin,
                    resolved.native.plugin_ids()
                );
            }
            other => panic!("no plugin id is known for the {other} corpus"),
        }
    }
    DirectivePlugins {
        native: resolved.native,
        hosted_jars: resolved.hosted_jars,
        hosted_options,
    }
}

#[derive(Clone, Copy)]
struct LanePluginContext<'a> {
    plugins: &'a DirectivePlugins,
    module_name: &'a str,
    features: &'a krusty::features::LangFeatures,
}

fn start_box_lane_host(
    context: LanePluginContext<'_>,
) -> Result<krusty_plugin_host::Host, Outcome> {
    let language = context.features.language_version().to_string();
    let api = context.features.api_version().to_string();
    box_plugin_host::start_host(
        krusty::kotlin_version::environment_release(),
        box_plugin_host::HostConfig {
            hosted_jars: &context.plugins.hosted_jars,
            plugin_options: &context.plugins.hosted_options,
            extra_classpath: &[],
            module_name: context.module_name,
            language_version: &language,
            api_version: &api,
            jvm_target: "1.8",
        },
    )
    .map_err(Outcome::Harness)
}

fn emit_lane_analyzed<B: Backend>(
    analysis: krusty::frontend::StreamingSourceSetAnalysis,
    stems: &[String],
    backend: &B,
    plugin_context: LanePluginContext<'_>,
    diags: &mut DiagSink,
) -> Result<Vec<Artifact>, Outcome> {
    if plugin_context.plugins.hosted_jars.is_empty() {
        return Ok(krusty::compiler::emit_analyzed(
            analysis, stems, backend, diags,
        ));
    }
    let mut host = start_box_lane_host(plugin_context)?;
    let paths: Vec<String> = stems.iter().map(|stem| format!("{stem}.kt")).collect();
    let mut artifacts = Vec::new();
    krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
        analysis,
        stems,
        &paths,
        backend,
        &mut host,
        diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    Ok(artifacts)
}

fn emit_lane_module<B: Backend, M: krusty::backend::DependencyMetadata>(
    session: &mut krusty::compiler::EmissionSession<'_, B>,
    analysis: krusty::frontend::StreamingSourceSetAnalysis,
    stems: &[String],
    metadata: &M,
    plugin_context: LanePluginContext<'_>,
    diags: &mut DiagSink,
) -> Result<Option<krusty::compiler::EmittedDependencyModule>, Outcome> {
    if plugin_context.plugins.hosted_jars.is_empty() {
        return Ok(session.emit_module(analysis, stems, metadata, diags));
    }
    let mut host = start_box_lane_host(plugin_context)?;
    let paths: Vec<String> = stems.iter().map(|stem| format!("{stem}.kt")).collect();
    Ok(krusty::plugin_ir_apply::emit_module_with_module_ir_plugin(
        session, analysis, stems, &paths, metadata, &mut host, diags,
    ))
}

/// Directive-selected KLIBs for a native or wasm case, the same libraries the KLIB reference
/// compiles that case against. The JVM lane uses the jars from `classpath_jars_for` instead.
fn directive_klib_dependencies(
    directive_source: &str,
    target: krusty::compilation_target::CompilationTarget,
) -> Vec<PathBuf> {
    krusty::toolchain::klib_libraries_for(directive_source, target)
        .unwrap_or_else(|error| panic!("{error}"))
}

/// Wasm publishes kotlin-test separately from its stdlib. Retain it as an ordinary dependency:
/// these coordinates select the exact target/version but confer no compiler intrinsic authority.
pub(super) fn wasm_test_library(
    target: krusty::compilation_target::CompilationTarget,
    release: krusty::kotlin_version::KotlinVersion,
) -> Option<krusty::klib_libraries::KlibLibraryInput> {
    use krusty::compilation_target::CompilationTarget;
    let artifact = match target {
        CompilationTarget::WasmJs => "kotlin-test-wasm-js",
        CompilationTarget::WasmWasi => "kotlin-test-wasm-wasi",
        _ => return None,
    };
    let version = release.to_string();
    let path = krusty::toolchain::ensure_maven_artifact(
        "org.jetbrains.kotlin",
        artifact,
        &version,
        "klib",
    )
    .unwrap_or_else(|| panic!("cannot provision exact {artifact}:{version}"));
    Some(krusty::klib_libraries::KlibLibraryInput::dependency(path))
}

fn klib_stdlib_semantics(
    target: krusty::compilation_target::CompilationTarget,
) -> krusty::klib_libraries::KlibStdlibSemantics {
    use krusty::compilation_target::CompilationTarget;
    use krusty::klib_libraries::KlibStdlibSemantics;

    match target {
        CompilationTarget::Native => KlibStdlibSemantics::Native,
        CompilationTarget::WasmJs | CompilationTarget::WasmWasi => KlibStdlibSemantics::Wasm,
        CompilationTarget::Js => KlibStdlibSemantics::Plain,
        CompilationTarget::Jvm => panic!("JVM box libraries cannot ingest a KLIB stdlib"),
    }
}

/// The target's stdlib KLIB, and kotlin-test's on Wasm.
fn platform_inputs(
    target: krusty::compilation_target::CompilationTarget,
    release: krusty::kotlin_version::KotlinVersion,
) -> Result<Vec<krusty::klib_libraries::KlibLibraryInput>, Outcome> {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(target, release)
        .map_err(Outcome::Harness)?;
    let mut inputs = vec![krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
        stdlib,
        klib_stdlib_semantics(target),
    )];
    inputs.extend(wasm_test_library(target, release));
    Ok(inputs)
}

/// Open `platform` and the case's `libraries` as the target's compiler opens a program's, each
/// signature several of them serialize linked as that platform's kotlinc links it under `profile`.
fn open_klib_inputs(
    target: krusty::compilation_target::CompilationTarget,
    platform: Vec<krusty::klib_libraries::KlibLibraryInput>,
    libraries: Vec<krusty::klib_libraries::KlibLibraryInput>,
    profile: krusty::kotlin_version::ReferenceProfile,
) -> Result<
    (
        krusty::klib_libraries::KlibLibraries,
        Vec<krusty_native::ImportLibrary>,
    ),
    String,
> {
    if target == krusty::compilation_target::CompilationTarget::Native {
        let native_target = krusty_native::NativeTarget::host()
            .ok_or_else(|| "the host has no Native target".to_string())?;
        let inputs = libraries.into_iter().chain(platform).collect::<Vec<_>>();
        let platform_libraries =
            krusty_native::PlatformLibraries::prebuilt(profile.release(), native_target)
                .map_err(|error| error.to_string())?;
        return krusty_native::NativeKlibInputs::open_with_platform(
            &inputs,
            native_target,
            krusty_native::signature_link(profile),
            &platform_libraries,
        )
        .map(krusty_native::NativeKlibInputs::into_parts)
        .map_err(|error| error.to_string());
    }
    krusty_wasm::open_program_libraries(platform, libraries, profile)
        .map(|libraries| (libraries, Vec::new()))
        .map_err(|error| error.to_string())
}

type DecodedStdlib = (
    krusty::compilation_target::CompilationTarget,
    krusty::kotlin_version::KotlinVersion,
    krusty::klib_libraries::KlibLibraries,
    Vec<krusty_native::ImportLibrary>,
);

thread_local! {
    /// Each target and release's stdlib KLIB, opened once per worker thread. Compilations
    /// share the decoded declarations and the matching Native import libraries.
    static STDLIB_KLIBS: std::cell::RefCell<Vec<DecodedStdlib>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The file the most recent panic on this thread was raised in, recorded by the panic hook so
    /// a caught panic can be attributed to a backend or to the rest of the compiler.
    static LAST_PANIC_FILE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Analyze `sources` for `target` and emit them with `backend`; every artifact, or why not.
/// A diagnostic beginning with `decline_prefix` is the backend declining a construct.
pub fn compile<B: Backend>(
    sources: &[(String, String)],
    directive_source: &str,
    target: TestTarget,
    backend: &B,
    module_name: &str,
    decline_prefix: &str,
) -> Result<CompiledProgram, Outcome> {
    let features = krusty::features::LangFeatures::from_source_in_environment(directive_source);
    compile_with_features(
        sources,
        directive_source,
        target,
        backend,
        module_name,
        decline_prefix,
        &features,
    )
}

pub fn compile_with_features<B: Backend>(
    sources: &[(String, String)],
    directive_source: &str,
    target: TestTarget,
    backend: &B,
    module_name: &str,
    decline_prefix: &str,
    features: &krusty::features::LangFeatures,
) -> Result<CompiledProgram, Outcome> {
    let inputs = sources
        .iter()
        .map(|(stem, source)| SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    compile_source_inputs_with_features(
        &inputs,
        directive_source,
        target,
        backend,
        module_name,
        decline_prefix,
        features,
    )
}

pub(crate) fn compile_source_inputs_with_features<B: Backend>(
    inputs: &[SourceInput<'_>],
    directive_source: &str,
    target: TestTarget,
    backend: &B,
    module_name: &str,
    decline_prefix: &str,
    features: &krusty::features::LangFeatures,
) -> Result<CompiledProgram, Outcome> {
    let stems = inputs
        .iter()
        .map(|input| {
            input
                .file_stem
                .expect("a corpus file has a stem")
                .to_owned()
        })
        .collect::<Vec<_>>();
    let compilation_target = backend.compilation_target();
    if compilation_target != target.compilation_target() {
        return Err(Outcome::Harness(format!(
            "the {target:?} corpus lane received a {compilation_target:?} backend"
        )));
    }
    let dependencies = directive_klib_dependencies(directive_source, compilation_target);
    let PlatformLibraries {
        semantics,
        native_imports,
    } = stdlib_platform(target, &dependencies, &[], directive_source, features)?;
    let plugins = directive_plugins(directive_source, compilation_target);
    let platform = krusty::frontend::PlatformProvider::new(compilation_target, semantics)
        .with_native_plugins(plugins.native.clone());
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        inputs,
        platform,
        &Session::new(features.clone(), module_name),
        &mut diags,
    );
    if let Some(first) = first_error(&diags, 0) {
        return Err(Outcome::Frontend(first.msg.clone()));
    }
    let plugin_context = LanePluginContext {
        plugins: &plugins,
        module_name,
        features,
    };
    let artifacts = if super::box_klib_bytes::capturing() {
        let metadata = super::box_klib_bytes::metadata_backend(target, directive_source)
            .map_err(Outcome::Harness)?;
        let observer = super::box_klib_bytes::MetadataObserver(metadata);
        let mut session = krusty::compiler::EmissionSession::new(backend);
        if emit_lane_module(
            &mut session,
            analysis,
            &stems,
            &observer,
            plugin_context,
            &mut diags,
        )?
        .is_none()
            && !diags.has_errors()
        {
            return Err(Outcome::Harness(
                "source emission failed without a diagnostic".into(),
            ));
        }
        session.finish(module_name, &mut diags)
    } else {
        emit_lane_analyzed(analysis, &stems, backend, plugin_context, &mut diags)?
    };
    if let Some(decline) = diags
        .diags
        .iter()
        .find_map(|diagnostic| diagnostic.msg.strip_prefix(decline_prefix))
    {
        return Err(Outcome::Declined(
            decline.trim_end_matches(" yet").to_string(),
        ));
    }
    if let Some(first) = first_error(&diags, 0) {
        return Err(Outcome::Frontend(first.msg.clone()));
    }
    Ok(CompiledProgram {
        artifacts,
        native_imports,
    })
}

/// Compile a named fixture with the source memberships declared by its folded module.
pub(crate) fn with_source_fragments<T>(
    source: &str,
    run: impl FnOnce(&[SourceInput<'_>]) -> T,
) -> T {
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    let [unit] = units.as_slice() else {
        panic!("the common and platform sources compile as one module");
    };
    assert!(unit.common_file_count != 0 && unit.common_file_count < unit.files.len());
    run(&module_source_inputs(unit).expect("valid fragment memberships"))
}

fn module_source_inputs(
    unit: &krusty::conformance::ModuleUnit,
) -> Result<Vec<SourceInput<'_>>, String> {
    let memberships = unit.source_memberships()?;
    Ok(unit
        .files
        .iter()
        .enumerate()
        .map(|(index, (stem, source))| {
            let input = SourceInput::kotlin(source).with_file_stem(stem);
            let input = match memberships.get(index) {
                Some(fragment) => input.with_fragment(*fragment),
                None => input,
            };
            if index < unit.common_file_count {
                input.common()
            } else {
                input
            }
        })
        .collect())
}

/// The KLIB archives one corpus module is analyzed against: its dependency closure, and the
/// subset of those archives that are friends.
pub(crate) struct ModuleDependencies<'a> {
    klibs: &'a [PathBuf],
    friends: &'a [PathBuf],
}

/// Analyze one independently built corpus module against the exact KLIB artifacts of its
/// dependencies. `common_file_count` is the dependency-first `dependsOn` prefix folded into this
/// unit; those sources remain common rather than being flattened into platform sources.
fn module_features(
    directive_source: &str,
    common_file_count: usize,
) -> krusty::features::LangFeatures {
    let mut features = krusty::features::LangFeatures::from_source_in_environment(directive_source);
    if common_file_count != 0 {
        features.enable("MultiPlatformProjects");
    }
    features
}

pub fn analyze_module(
    unit: &krusty::conformance::ModuleUnit,
    module_name: &str,
    module_dependencies: ModuleDependencies<'_>,
    directive_source: &str,
    target: TestTarget,
    backend_target: krusty::compilation_target::CompilationTarget,
    diags: &mut DiagSink,
) -> Result<
    (
        krusty::frontend::StreamingSourceSetAnalysis,
        Vec<String>,
        Vec<krusty_native::ImportLibrary>,
    ),
    Outcome,
> {
    if backend_target != target.compilation_target() {
        return Err(Outcome::Harness(format!(
            "the {target:?} corpus lane received a {backend_target:?} backend"
        )));
    }
    let inputs = module_source_inputs(unit).map_err(Outcome::Harness)?;
    let stems = unit
        .files
        .iter()
        .map(|(stem, _)| stem.clone())
        .collect::<Vec<_>>();
    let mut dependencies = module_dependencies.klibs.to_vec();
    dependencies.extend(directive_klib_dependencies(
        directive_source,
        backend_target,
    ));
    let features = module_features(directive_source, unit.common_file_count);
    let PlatformLibraries {
        semantics,
        native_imports,
    } = stdlib_platform(
        target,
        &dependencies,
        module_dependencies.friends,
        directive_source,
        &features,
    )?;
    let plugins = directive_plugins(directive_source, backend_target);
    let platform = krusty::frontend::PlatformProvider::new(backend_target, semantics)
        .with_native_plugins(plugins.native.clone());
    let diagnostics_start = diags.diags.len();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        platform,
        &Session::new(features.clone(), module_name),
        diags,
    );
    if let Some(first) = first_error(diags, diagnostics_start) {
        return Err(Outcome::Frontend(first.msg.clone()));
    }
    Ok((analysis, stems, native_imports))
}

#[derive(Clone)]
struct GeneratedDependency {
    archive: PathBuf,
    transitive: Vec<PathBuf>,
}

struct GeneratedRoot(PathBuf);

impl Drop for GeneratedRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn diagnostic_outcome(diags: &DiagSink, decline_prefix: &str) -> Option<Outcome> {
    if let Some(decline) = diags
        .diags
        .iter()
        .find_map(|diagnostic| diagnostic.msg.strip_prefix(decline_prefix))
    {
        return Some(Outcome::Declined(
            decline.trim_end_matches(" yet").to_string(),
        ));
    }
    first_error(diags, 0).map(|first| Outcome::Frontend(first.msg.clone()))
}

fn write_dependency_archive(
    root: &Path,
    ordinal: usize,
    artifacts: &[Artifact],
) -> Result<PathBuf, Outcome> {
    let archive = root.join(format!("module-{ordinal}"));
    for (name, bytes) in artifacts {
        let relative = Path::new(name);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(Outcome::Harness(format!(
                "generated KLIB contains an unsafe artifact path {name:?}"
            )));
        }
        let output = archive.join(relative);
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                Outcome::Failed(format!("creating generated KLIB directory: {error}"))
            })?;
        }
        std::fs::write(&output, bytes).map_err(|error| {
            Outcome::Failed(format!("writing generated KLIB artifact {name}: {error}"))
        })?;
    }
    Ok(archive)
}

/// The KLIBs one module is analyzed against, its dependencies first and then their transitive
/// closure in link order, and the subset of those archives that are friends.
fn dependency_closure(
    unit: &krusty::conformance::ModuleUnit,
    generated: &BTreeMap<String, GeneratedDependency>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), Outcome> {
    let mut dependency_klibs = Vec::new();
    let mut friend_klibs = Vec::new();
    let mut seen = BTreeSet::new();
    for dependency in &unit.deps {
        let Some(archive) = generated.get(dependency) else {
            return Err(Outcome::Harness(format!(
                "module dependency {dependency} was not built"
            )));
        };
        for path in std::iter::once(&archive.archive).chain(&archive.transitive) {
            if seen.insert(path.clone()) {
                dependency_klibs.push(path.clone());
            }
        }
        if unit.friends.contains(dependency) {
            friend_klibs.push(archive.archive.clone());
        }
    }
    Ok((dependency_klibs, friend_klibs))
}

/// One multi-module corpus case: where its generated KLIBs live, the case name, and its source
/// modules in dependency order.
pub struct ModuleCase<'a> {
    pub scratch: &'a Path,
    pub stem: &'a str,
    pub modules: &'a [krusty::conformance::ModuleUnit],
}

/// Analyze each source module against only its declared dependency KLIB closure, emit all target
/// code through one backend session, and retain every generated dependency as a distinct archive.
/// The target lane supplies `metadata`: Native owns its concrete Konan target here, while each Wasm
/// lane owns its exact JS/WASI platform.
pub fn compile_modules<B: Backend, M: krusty::backend::DependencyMetadata>(
    case: ModuleCase<'_>,
    directive_source: &str,
    target: TestTarget,
    backend: &B,
    metadata: &M,
    decline_prefix: &str,
) -> Result<CompiledProgram, Outcome> {
    let ModuleCase {
        scratch,
        stem,
        modules,
    } = case;
    let compilation_target = backend.compilation_target();
    if compilation_target != target.compilation_target() {
        return Err(Outcome::Harness(format!(
            "the {target:?} corpus lane received a {compilation_target:?} backend"
        )));
    }
    if metadata.compilation_target() != compilation_target {
        return Err(Outcome::Harness(format!(
            "the {target:?} corpus lane received {:?} dependency metadata",
            metadata.compilation_target()
        )));
    }
    let generated_root = GeneratedRoot(scratch.join(format!(
        ".krusty-klib-{stem}-{}-{}",
        std::process::id(),
        rayon::current_thread_index().unwrap_or(0)
    )));
    if let Err(error) = std::fs::create_dir_all(&generated_root.0) {
        return Err(Outcome::Failed(format!(
            "creating generated KLIB root: {error}"
        )));
    }

    let mut session = krusty::compiler::EmissionSession::new(backend);
    let mut diags = DiagSink::new();
    let mut generated = BTreeMap::<String, GeneratedDependency>::new();
    let mut native_imports = Vec::new();
    let plugins = directive_plugins(directive_source, compilation_target);
    for (ordinal, unit) in modules.iter().enumerate() {
        let (dependency_klibs, friend_klibs) = dependency_closure(unit, &generated)?;
        let (analysis, stems, module_imports) = analyze_module(
            unit,
            &unit.name,
            ModuleDependencies {
                klibs: &dependency_klibs,
                friends: &friend_klibs,
            },
            directive_source,
            target,
            compilation_target,
            &mut diags,
        )?;
        let features = module_features(directive_source, unit.common_file_count);
        native_imports.extend(module_imports);
        let Some(dependency) = emit_lane_module(
            &mut session,
            analysis,
            &stems,
            metadata,
            LanePluginContext {
                plugins: &plugins,
                module_name: &unit.name,
                features: &features,
            },
            &mut diags,
        )?
        else {
            let outcome = diagnostic_outcome(&diags, decline_prefix).unwrap_or_else(|| {
                Outcome::Harness("module emission failed without a diagnostic".to_string())
            });
            return Err(outcome);
        };
        super::box_klib_bytes::capture_artifacts(&unit.name, dependency.artifacts());
        let archive = write_dependency_archive(&generated_root.0, ordinal, dependency.artifacts())?;
        generated.insert(
            unit.name.clone(),
            GeneratedDependency {
                archive,
                transitive: dependency_klibs,
            },
        );
    }
    let artifacts = session.finish("box", &mut diags);
    let outcome = diagnostic_outcome(&diags, decline_prefix);
    if let Some(outcome) = outcome {
        return Err(outcome);
    }
    Ok(CompiledProgram {
        artifacts,
        native_imports,
    })
}

/// Link a module graph the way kotlinc links it: every module but the last is compiled into a
/// KLIB only, and the program is the last module's source compiled against those KLIBs, so every
/// other module's code reaches the program from the bodies its KLIB records.
pub fn compile_modules_from_klibs<B: Backend>(
    case: ModuleCase<'_>,
    directive_source: &str,
    target: TestTarget,
    backend: &B,
    library: &krusty::klib_writer::backend::KlibBackend,
    decline_prefix: &str,
) -> Result<CompiledProgram, Outcome> {
    let ModuleCase {
        scratch,
        stem,
        modules,
    } = case;
    let compilation_target = backend.compilation_target();
    if compilation_target != target.compilation_target()
        || Backend::compilation_target(library) != compilation_target
    {
        return Err(Outcome::Harness(format!(
            "the {target:?} corpus lane received a backend of another target"
        )));
    }
    let Some((program, libraries)) = modules.split_last() else {
        return Err(Outcome::Harness(
            "a module graph has no final source module".to_string(),
        ));
    };
    let generated_root = GeneratedRoot(scratch.join(format!(
        ".krusty-klib-route-{stem}-{}-{}",
        std::process::id(),
        rayon::current_thread_index().unwrap_or(0)
    )));
    if let Err(error) = std::fs::create_dir_all(&generated_root.0) {
        return Err(Outcome::Failed(format!(
            "creating generated KLIB root: {error}"
        )));
    }
    let mut diags = DiagSink::new();
    let mut generated = BTreeMap::<String, GeneratedDependency>::new();
    let mut native_imports = Vec::new();
    let plugins = directive_plugins(directive_source, compilation_target);
    for (ordinal, unit) in libraries.iter().enumerate() {
        let (dependency_klibs, friend_klibs) = dependency_closure(unit, &generated)?;
        let (analysis, stems, module_imports) = analyze_module(
            unit,
            &unit.name,
            ModuleDependencies {
                klibs: &dependency_klibs,
                friends: &friend_klibs,
            },
            directive_source,
            target,
            compilation_target,
            &mut diags,
        )?;
        let features = module_features(directive_source, unit.common_file_count);
        native_imports.extend(module_imports);
        // Each library's manifest lists the modules it was compiled against, as kotlinc's does, so
        // a program reaches the declarations its bodies call through that graph.
        let library = library.clone().with_dependencies(unit.deps.clone());
        let artifacts = emit_lane_analyzed(
            analysis,
            &stems,
            &library,
            LanePluginContext {
                plugins: &plugins,
                module_name: &unit.name,
                features: &features,
            },
            &mut diags,
        )?;
        if let Some(outcome) = diagnostic_outcome(&diags, decline_prefix) {
            return Err(outcome);
        }
        let archive = write_dependency_archive(&generated_root.0, ordinal, &artifacts)?;
        generated.insert(
            unit.name.clone(),
            GeneratedDependency {
                archive,
                transitive: dependency_klibs,
            },
        );
    }
    let (mut dependency_klibs, friend_klibs) = dependency_closure(program, &generated)?;
    if matches!(target, TestTarget::WasmJs | TestTarget::WasmWasi) {
        // kotlinc-wasm's program lists its libraries in the graph's dependency-first order, which a
        // link to the first library declaring a signature reads.
        dependency_klibs.sort_by_key(|archive| {
            libraries.iter().position(|unit| {
                generated.get(&unit.name).map(|built| &built.archive) == Some(archive)
            })
        });
    }
    let (analysis, stems, module_imports) = analyze_module(
        program,
        "box",
        ModuleDependencies {
            klibs: &dependency_klibs,
            friends: &friend_klibs,
        },
        directive_source,
        target,
        compilation_target,
        &mut diags,
    )?;
    let features = module_features(directive_source, program.common_file_count);
    native_imports.extend(module_imports);
    let artifacts = emit_lane_analyzed(
        analysis,
        &stems,
        backend,
        LanePluginContext {
            plugins: &plugins,
            module_name: "box",
            features: &features,
        },
        &mut diags,
    )?;
    if let Some(outcome) = diagnostic_outcome(&diags, decline_prefix) {
        return Err(outcome);
    }
    Ok(CompiledProgram {
        artifacts,
        native_imports,
    })
}

/// Preserve accepted-but-failing programs at their owning execution boundary. The report's path
/// travels with the failure, so the original CI job contains everything needed for inspection.
pub fn retain_failure(
    label: &str,
    source: &str,
    artifacts: &[(String, Vec<u8>)],
    outcome: Outcome,
) -> Outcome {
    if !matches!(
        outcome,
        Outcome::Failed(_) | Outcome::Harness(_) | Outcome::CompilerPanic(_)
    ) {
        return outcome;
    }
    let mut files = artifacts
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    files.push(("source.kt", source.as_bytes()));
    let report = format!("case: {label}\n{outcome:?}");
    let evidence = match crate::failure_evidence::retain(label, &report, &files) {
        Ok(path) => format!("failure artifacts: {}", path.display()),
        Err(error) => format!("could not preserve failure artifacts: {error}"),
    };
    match outcome {
        Outcome::Failed(reason) => Outcome::Failed(format!("{reason}; {evidence}")),
        Outcome::Harness(reason) => Outcome::Harness(format!("{reason}; {evidence}")),
        Outcome::CompilerPanic(reason) => Outcome::CompilerPanic(format!("{reason}; {evidence}")),
        other => other,
    }
}

/// Run a program with the lane's deadline; its framed verdict.
pub fn run_program(command: &mut Command) -> Outcome {
    let invocation = format!(
        "program {:?}; arguments {:?}; cwd {:?}; {}",
        command.get_program(),
        command.get_args().collect::<Vec<_>>(),
        command.get_current_dir(),
        deadline_evidence(RUN_DEADLINE)
    );
    let result = timed(Stage::Run, || run_with_deadline(command, RUN_DEADLINE));
    verdict(&invocation, result)
}

fn deadline_evidence(deadline: ProgramDeadline) -> String {
    format!(
        "deadline {}s of CPU time, {}s in all",
        deadline.cpu.as_secs(),
        deadline.wall.as_secs()
    )
}

/// Run a `wasm-js` loader on this thread's resident Node process, with the lane's deadline; its
/// framed verdict. The verdict is [`run_program`]'s for the same output.
pub fn run_resident_node(loader: &Path) -> Outcome {
    let invocation = format!(
        "resident node; program {loader:?}; {}",
        deadline_evidence(RUN_DEADLINE)
    );
    let result = timed(Stage::Run, || {
        match super::box_lane_node_runner::run(loader, RUN_DEADLINE) {
            Ok(run) => {
                let stdout = captured_tail(&run.stdout);
                let stderr = captured_tail(&run.stderr);
                let stdout_text = String::from_utf8_lossy(&stdout.bytes).into_owned();
                if run.exit_status != 0 {
                    return Err(ProgramRunError::Program(non_success_report(
                        &format!("exit status: {}", run.exit_status),
                        &stdout,
                        &stdout_text,
                        &stderr,
                    )));
                }
                Ok(ProgramOutput {
                    stdout: stdout_text,
                    result_frames: stdout.result_frames,
                })
            }
            Err(super::box_lane_node_runner::NodeRunError::Harness(error)) => {
                Err(ProgramRunError::Harness(error))
            }
            Err(super::box_lane_node_runner::NodeRunError::Deadline(expired, evidence)) => {
                Err(ProgramRunError::Program(format!("{expired}; {evidence}")))
            }
        }
    });
    verdict(&invocation, result)
}

fn verdict(invocation: &str, result: Result<ProgramOutput, ProgramRunError>) -> Outcome {
    let outcome = match result {
        // The entry prints what `box()` returned after `BOX_RESULT_FRAME`, and nothing after it:
        // the answer is every byte past the one frame. Anything before it is the PROGRAM's own
        // output — `controlStructures/kt513.kt` builds a list and `println`s it before returning
        // `OK` — which the JVM lane never sees, because there the answer is a return value rather
        // than a stream. The answer is compared whole, so one that spans lines (`"FAIL\nOK"`) is
        // the wrong answer it is, not a last line that happens to read OK.
        Ok(output) => framed_outcome(output),
        Err(ProgramRunError::Harness(error)) => Outcome::Harness(error),
        Err(ProgramRunError::Program(error)) => Outcome::Failed(error),
    };
    match outcome {
        Outcome::Failed(reason) => Outcome::Failed(format!("{invocation}; {reason}")),
        Outcome::Harness(reason) => Outcome::Harness(format!("{invocation}; {reason}")),
        other => other,
    }
}

/// The bounded tail and frame count of output a program has already finished writing.
fn captured_tail(bytes: &[u8]) -> CapturedOutput {
    output_tail(bytes).expect("reading a byte slice cannot fail")
}

#[derive(Debug, PartialEq, Eq)]
enum ProgramRunError {
    Harness(String),
    Program(String),
}

/// Run the program with a deadline; its stdout, or what went wrong.
///
/// Both pipes are drained concurrently into bounded trailing buffers. Waiting before draining can
/// deadlock once either pipe fills; retaining output without a bound lets a broken program fill the
/// host until the deadline. Keeping the tail preserves the final result frame.
fn run_with_deadline(
    command: &mut Command,
    deadline: ProgramDeadline,
) -> Result<ProgramOutput, ProgramRunError> {
    let mut child = super::common::spawn_freshly_written(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|error| ProgramRunError::Harness(format!("could not start the program: {error}")))?;
    let stdout = child.stdout.take().expect("piped child stdout");
    let stderr = child.stderr.take().expect("piped child stderr");
    let stdout = std::thread::spawn(move || output_tail(stdout));
    let stderr = std::thread::spawn(move || output_tail(stderr));
    let clock = ProgramClock::start(child.id(), deadline);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => match clock.expired() {
                None => std::thread::sleep(Duration::from_millis(2)),
                Some(expired) => {
                    let evidence = clock.evidence();
                    let _ = child.kill();
                    let _ = child.wait();
                    let stdout =
                        captured_output(stdout, "stdout").map_err(ProgramRunError::Harness)?;
                    let stderr =
                        captured_output(stderr, "stderr").map_err(ProgramRunError::Harness)?;
                    return Err(ProgramRunError::Program(format!(
                        "{expired}; stdout (bounded tail) {:?}; stderr (bounded tail) {:?}; {evidence}",
                        String::from_utf8_lossy(&stdout.bytes),
                        String::from_utf8_lossy(&stderr.bytes)
                    )));
                }
            },
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout.join();
                let _ = stderr.join();
                return Err(ProgramRunError::Harness(format!(
                    "waiting for the program: {error}"
                )));
            }
        }
    };
    let stdout = captured_output(stdout, "stdout").map_err(ProgramRunError::Harness)?;
    let stderr = captured_output(stderr, "stderr").map_err(ProgramRunError::Harness)?;
    let stdout_text = String::from_utf8_lossy(&stdout.bytes).into_owned();
    if !status.success() {
        return Err(ProgramRunError::Program(non_success_report(
            &status.to_string(),
            &stdout,
            &stdout_text,
            &stderr,
        )));
    }
    Ok(ProgramOutput {
        stdout: stdout_text,
        result_frames: stdout.result_frames,
    })
}

fn non_success_report(
    status: &str,
    stdout: &CapturedOutput,
    stdout_text: &str,
    stderr: &CapturedOutput,
) -> String {
    format!(
        "exit {status}; stdout{} {stdout_text:?}; stderr{} {:?}",
        if stdout.truncated {
            " (truncated to tail)"
        } else {
            ""
        },
        if stderr.truncated {
            " (truncated to tail)"
        } else {
            ""
        },
        String::from_utf8_lossy(&stderr.bytes).trim()
    )
}

#[derive(Debug, PartialEq, Eq)]
struct ProgramOutput {
    stdout: String,
    /// Counted while draining, before the bounded tail can discard an earlier marker.
    result_frames: usize,
}

struct CapturedOutput {
    bytes: Vec<u8>,
    truncated: bool,
    result_frames: usize,
}

fn output_tail(mut input: impl Read) -> std::io::Result<CapturedOutput> {
    output_tail_with_limit(&mut input, OUTPUT_TAIL_LIMIT)
}

fn output_tail_with_limit(mut input: impl Read, limit: usize) -> std::io::Result<CapturedOutput> {
    assert!(limit > 0, "output tail limit must be positive");
    let mut tail = VecDeque::with_capacity(limit);
    let marker = BOX_RESULT_FRAME.as_bytes();
    let mut marker_prefix = Vec::with_capacity(marker.len().saturating_sub(1));
    let mut result_frames = 0;
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let read = input.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        // Count over the complete stream while retaining only a bounded diagnostic tail. Keep the
        // preceding marker-length prefix so a frame split across reads is counted exactly once.
        let prefix_len = marker_prefix.len();
        marker_prefix.extend_from_slice(&chunk[..read]);
        result_frames += marker_prefix
            .windows(marker.len())
            .enumerate()
            .filter(|(start, window)| *start + marker.len() > prefix_len && *window == marker)
            .count();
        let keep_from = marker_prefix
            .len()
            .saturating_sub(marker.len().saturating_sub(1));
        marker_prefix.drain(..keep_from);

        tail.extend(&chunk[..read]);
        if tail.len() > limit {
            truncated = true;
            tail.drain(..tail.len() - limit);
        }
    }
    Ok(CapturedOutput {
        bytes: tail.into(),
        truncated,
        result_frames,
    })
}

fn captured_output(
    capture: std::thread::JoinHandle<std::io::Result<CapturedOutput>>,
    stream: &str,
) -> Result<CapturedOutput, String> {
    capture
        .join()
        .map_err(|_| format!("capturing {stream}: reader panicked"))?
        .map_err(|error| format!("capturing {stream}: {error}"))
}

fn framed_outcome(output: ProgramOutput) -> Outcome {
    let stdout = output.stdout;
    match (output.result_frames, stdout.split_once(BOX_RESULT_FRAME)) {
        (frames, _) if frames > 1 => {
            Outcome::Failed("the program printed more than one box result frame".to_string())
        }
        (1, Some((_, "OK"))) => Outcome::Pass,
        (1, Some((_, answer))) => Outcome::Failed(format!("box() answered {answer:?}")),
        (1, None) => Outcome::Failed(
            "the bounded stdout tail discarded the program's only box result frame".to_string(),
        ),
        (0, _) => Outcome::Failed(format!(
            "the program ended without framing an answer; stdout {stdout:?}"
        )),
        _ => Outcome::Failed("inconsistent box result-frame accounting".to_string()),
    }
}

#[cfg(test)]
fn complete_program_output(stdout: String) -> ProgramOutput {
    ProgramOutput {
        result_frames: stdout.matches(BOX_RESULT_FRAME).count(),
        stdout,
    }
}

/// Expand runner-provided declarations and recover the Kotlin source set represented by one corpus
/// file. Case-wide directives are still read from the whole source; the text before the first
/// `// FILE:` also stays in the first Kotlin block, as Kotlin's test infrastructure keeps it.
pub fn prepare_sources(
    source: &str,
    fallback_stem: &str,
    target: TestTarget,
) -> Result<Vec<(String, String)>, Outcome> {
    let prepared = krusty::conformance::prepare_test_source(source, target);
    let mut sources = if krusty::conformance::contains_directive(source, "FILE") {
        let (kotlin, java) =
            krusty::conformance::split_files(&prepared).map_err(Outcome::Harness)?;
        if !java.is_empty() {
            return Err(Outcome::NotApplicable(
                "contains Java source blocks unavailable to this target",
            ));
        }
        if kotlin.is_empty() {
            return Err(Outcome::NotApplicable("contains no Kotlin source blocks"));
        }
        kotlin
    } else {
        vec![(fallback_stem.to_string(), prepared)]
    };
    if krusty::conformance::directive(source, "WITH_COROUTINES") {
        let helpers =
            krusty::conformance::coroutine_sources(source, krusty::conformance::COROUTINE_HELPERS)
                .map_err(Outcome::Harness)?;
        sources.extend(helpers);
    }
    Ok(sources)
}

/// Why a case that names its backends with `// TARGET_BACKEND:` does not apply to a lane outside
/// them.
pub const TARGETED_AT_ANOTHER_BACKEND: &str = "targeted at another backend";

/// Whether `file` is an owned fixture written only for other backends, as one for a JVM-only
/// compiler argument is. It is outside the lane rather than one of its not-applicable cases, whose
/// lists only shrink; every other reason an owned fixture does not apply is fatal.
fn outside_lane(file: &Path, result: &Outcome) -> bool {
    super::box_inventory::owned(file)
        && matches!(result, Outcome::SourceExcluded(reason) if *reason == TARGETED_AT_ANOTHER_BACKEND)
}

/// The selected cases within the lane, and how many owned fixtures were outside it.
fn within_lane(outcomes: Vec<(&PathBuf, Outcome)>) -> (Vec<(&PathBuf, Outcome)>, usize) {
    let selected = outcomes.len();
    let within: Vec<_> = outcomes
        .into_iter()
        .filter(|(file, result)| !outside_lane(file, result))
        .collect();
    let outside = selected - within.len();
    (within, outside)
}

/// The cases a lane's score counts: every scanned case it applies to.
fn applicable_cases(scanned: &[(&PathBuf, Outcome)]) -> usize {
    scanned
        .iter()
        .filter(|(_, result)| !result.is_not_applicable())
        .count()
}

fn checked_outcome(file: &Path, result: &Outcome) -> Result<box_ratchet::Outcome, String> {
    if super::box_inventory::owned(file)
        && (result.is_not_applicable()
            || matches!(result, Outcome::Harness(_) | Outcome::CompilerPanic(_)))
    {
        return Err(format!(
            "owned box case {} has fatal outcome: {result:?}",
            file.display()
        ));
    }
    Ok(ratchet_outcome(result))
}

#[test]
fn an_owned_fixture_for_other_backends_is_outside_the_lane() {
    let owned = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/multimodule/example.kt");
    let targeted = Outcome::SourceExcluded(TARGETED_AT_ANOTHER_BACKEND);
    assert!(outside_lane(&owned, &targeted));
    assert!(!outside_lane(&owned, &Outcome::SourceExcluded("muted")));
    assert!(!outside_lane(&owned, &Outcome::Pass));
    assert!(!outside_lane(Path::new("/upstream/a.kt"), &targeted));
}

#[test]
fn cases_outside_the_lane_leave_the_scan_and_the_score() {
    let regressions = Path::new(krusty::toolchain::checkout_root()).join("tests/box_regressions");
    let jvm_only = regressions.join("inlineScopes/a.kt");
    let jvm_only_too = regressions.join("inlineScopes/b.kt");
    let portable = regressions.join("portable.kt");
    let upstream_skip = PathBuf::from("/upstream/skip.kt");
    let upstream = PathBuf::from("/upstream/case.kt");
    let targeted = || Outcome::SourceExcluded(TARGETED_AT_ANOTHER_BACKEND);

    let (scanned, outside) = within_lane(vec![
        (&jvm_only, targeted()),
        (&portable, Outcome::Pass),
        (&upstream_skip, targeted()),
        (&upstream, Outcome::Declined("unsupported".into())),
    ]);
    assert_eq!(outside, 1);
    assert_eq!(
        scanned.iter().map(|(file, _)| *file).collect::<Vec<_>>(),
        [&portable, &upstream_skip, &upstream]
    );
    assert_eq!(applicable_cases(&scanned), 2);

    let (scanned, outside) =
        within_lane(vec![(&jvm_only, targeted()), (&jvm_only_too, targeted())]);
    assert_eq!(outside, 2);
    assert!(scanned.is_empty());
    assert_eq!(applicable_cases(&scanned), 0);
}

#[test]
fn owned_fatal_outcomes_cannot_be_blessed_as_box_failures() {
    let file = Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/multimodule/example.kt");
    for result in [
        Outcome::Harness("missing executable".into()),
        Outcome::CompilerPanic("panic".into()),
        Outcome::NotApplicable("contains no source"),
        Outcome::SourceExcluded("muted"),
    ] {
        assert_eq!(
            checked_outcome(&file, &result),
            Err(format!(
                "owned box case {} has fatal outcome: {result:?}",
                file.display()
            ))
        );
    }
    assert_eq!(
        checked_outcome(&file, &Outcome::Pass),
        Ok(box_ratchet::Outcome::Pass)
    );
    assert_eq!(
        checked_outcome(&file, &Outcome::Declined("unsupported".into())),
        Ok(box_ratchet::Outcome::Fail)
    );
    assert_eq!(
        checked_outcome(
            Path::new("/upstream/a.kt"),
            &Outcome::Harness("existing policy".into())
        ),
        Ok(box_ratchet::Outcome::Fail)
    );
}

/// Whether `outcome` is a run whose `box()` gave `answer`. A failed run quotes its whole answer,
/// and a retained failure appends where its artifacts are.
fn answers(outcome: &Outcome, answer: &str) -> bool {
    match outcome {
        Outcome::Pass => answer == "OK",
        Outcome::Failed(reason) => {
            answer != "OK" && reason.contains(&format!("box() answered {answer:?}"))
        }
        _ => false,
    }
}

/// Whether `outcome` is a run that ended without `box()` answering.
fn dies_before_answering(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Failed(reason) if !reason.contains("box() answered"))
}

#[test]
fn a_run_answers_what_its_box_returned() {
    assert!(answers(&Outcome::Pass, "OK"));
    assert!(!answers(&Outcome::Pass, "fail construction: C"));
    let failed = Outcome::Failed(
        "program \"p\"; box() answered \"fail construction: C\"; failure artifacts: a".to_string(),
    );
    assert!(answers(&failed, "fail construction: C"));
    assert!(!answers(&failed, "construction: C"));
    assert!(!answers(&failed, "OK"));
    assert!(!answers(&Outcome::Harness("x".to_string()), "OK"));
}

/// The platform's own kotlinc, named in an oracle failure.
fn reference_compiler(target: TestTarget) -> &'static str {
    match target {
        TestTarget::Native => "kotlinc-native",
        TestTarget::WasmJs => "kotlinc-wasm (wasm-js)",
        TestTarget::WasmWasi => "kotlinc-wasm (wasm-wasi)",
        TestTarget::Jvm => "kotlinc",
    }
}

fn outcome(
    lane: &dyn Lane,
    klib_route: &KlibRoute,
    scratch: &Path,
    file: &Path,
    source: &str,
) -> Outcome {
    let source = source.to_owned();
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Case");
    if super::box_inventory::owned(file) {
        // kotlinc on the JVM may itself fail on a program (a crash, a class the JVM refuses to
        // load). A program that names a key fixing such a defect on the JVM has no JVM answer to
        // require here. The JVM box lane checks that kotlinc fails and that krusty without the
        // keys fails the same way; the fixed program below must answer `OK`.
        let jvm_defect = krusty::kotlin_version::QuirkFixes::changes_answer_on(
            &source,
            krusty::kotlin_version::KotlincPlatform::Jvm,
        );
        if let Err(error) = timed(Stage::JvmOracle, || {
            super::box_reference_classes::checked_box(&source, stem)
        }) {
            if !jvm_defect {
                return Outcome::Harness(format!("required JVM oracle: {error}"));
            }
        }
    }
    // A case outside the lane has no lane oracle: kotlinc-native cannot compile a JVM-only module.
    if let Some(reason) = lane.not_applicable(&source) {
        return Outcome::SourceExcluded(reason);
    }
    // An owned program is portable: the lane's own kotlinc must answer what the JVM answered,
    // whether the case is one file or a module graph. A program that names a key giving the
    // JVM's behaviour where this lane's kotlinc has the quirk asserts what that kotlinc has no
    // key for. Without those keys krusty reproduces kotlinc's quirks, so the same program compiled
    // without them must give kotlinc's exact answer; `tests/kotlinc_defects_e2e.rs` pins each
    // quirk's behaviour as well.
    if super::box_inventory::owned(file) {
        let names_fixes = krusty::kotlin_version::QuirkFixes::changes_answer_on(
            &source,
            lane.test_target().kotlinc_platform(),
        );
        let oracle = timed(Stage::TargetOracle, || {
            super::box_klib_bytes::reference_answer(lane.test_target(), file, &source)
        });
        let compiler = reference_compiler(lane.test_target());
        match oracle {
            Ok(super::box_klib_bytes::ReferenceAnswer::Returned(answer)) if names_fixes => {
                let unfixed = krusty::kotlin_version::QuirkFixes::without_test_directives(&source);
                let reproduced =
                    lane_outcome(lane, &KlibRoute::new(false), scratch, file, stem, unfixed);
                if !answers(&reproduced, &answer) {
                    return Outcome::Harness(format!(
                        "without its quirk keys, krusty must answer {compiler}'s {answer:?}, \
                         got {reproduced:?}"
                    ));
                }
            }
            // kotlinc's program died before `box()` answered, as a quirk can make it do (a
            // segmentation fault, a trap, an uncaught exception): krusty's must not answer either.
            Err(error) if names_fixes && error.contains(" program exited with ") => {
                let unfixed = krusty::kotlin_version::QuirkFixes::without_test_directives(&source);
                let reproduced =
                    lane_outcome(lane, &KlibRoute::new(false), scratch, file, stem, unfixed);
                // kotlinc-wasm's own module the host refuses to compile is a program never built:
                // krusty rejects it, as it rejects what kotlinc-native cannot compile.
                let unbuildable = error.contains("CompileError: WebAssembly.Module()")
                    && matches!(reproduced, Outcome::Frontend(_));
                if !dies_before_answering(&reproduced) && !unbuildable {
                    return Outcome::Harness(format!(
                        "without its quirk keys, krusty's program must die as {compiler}'s does \
                         ({error}), got {reproduced:?}"
                    ));
                }
            }
            // kotlinc rejected or crashed compiling the program, as a quirk can make it do: krusty
            // must reject it too without the keys.
            Ok(super::box_klib_bytes::ReferenceAnswer::Rejected(reason)) if names_fixes => {
                if let Some(failure) =
                    rejection_without_keys(lane, scratch, file, stem, &source, compiler, &reason)
                {
                    return failure;
                }
            }
            Ok(super::box_klib_bytes::ReferenceAnswer::Crashed(reason)) if names_fixes => {
                if let Some(failure) =
                    rejection_without_keys(lane, scratch, file, stem, &source, compiler, &reason)
                {
                    return failure;
                }
            }
            Ok(super::box_klib_bytes::ReferenceAnswer::Returned(answer)) if answer == "OK" => {}
            Ok(super::box_klib_bytes::ReferenceAnswer::Returned(answer)) => {
                return Outcome::Harness(format!(
                    "required {compiler} oracle must return OK, got {answer:?}"
                ));
            }
            Ok(super::box_klib_bytes::ReferenceAnswer::Rejected(reason)) => {
                return Outcome::Harness(format!(
                    "the pinned {compiler} oracle rejected the program: {reason}"
                ));
            }
            Ok(super::box_klib_bytes::ReferenceAnswer::Crashed(reason)) => {
                return Outcome::Harness(format!(
                    "the pinned {compiler} oracle crashed on the program: {reason}"
                ));
            }
            Err(error) => {
                return Outcome::Harness(format!("required {compiler} oracle: {error}"));
            }
        }
    }
    lane_outcome(lane, klib_route, scratch, file, stem, source)
}

/// `Some(failure)` unless `source` without its quirk keys is rejected, as the reference compiler
/// rejected or crashed on it for `reason`.
fn rejection_without_keys(
    lane: &dyn Lane,
    scratch: &Path,
    file: &Path,
    stem: &str,
    source: &str,
    compiler: &str,
    reason: &str,
) -> Option<Outcome> {
    let unfixed = krusty::kotlin_version::QuirkFixes::without_test_directives(source);
    let reproduced = lane_outcome(lane, &KlibRoute::new(false), scratch, file, stem, unfixed);
    (!matches!(reproduced, Outcome::Frontend(_))).then(|| {
        Outcome::Harness(format!(
            "without its quirk keys, krusty must reject the program as {compiler} does \
             ({reason}), got {reproduced:?}"
        ))
    })
}

/// What the lane makes of `source` once its oracles agree: krusty compiles and runs it.
fn lane_outcome(
    lane: &dyn Lane,
    klib_route: &KlibRoute,
    scratch: &Path,
    file: &Path,
    stem: &str,
    source: String,
) -> Outcome {
    if let Some(reason) = lane.harness_limitation(&source) {
        return Outcome::Harness(reason.to_string());
    }
    // A case the quirks table declares as exercising a quirk compiles with that quirk fixed:
    // reproducing it would make kotlinc's own exception (or other defect answer) the expected one.
    let source = match krusty::kotlin_version::Quirk::covering_corpus_case(&file.to_string_lossy())
        .filter(|quirk| {
            quirk
                .platforms()
                .contains(&lane.test_target().kotlinc_platform())
        }) {
        Some(quirk) => {
            let directive = match quirk.kind() {
                krusty::kotlin_version::QuirkKind::Defect => "FIX_KOTLINC_DEFECTS",
                _ => "JVM_PLATFORM_BEHAVIOR",
            };
            format!("// {directive}: {}\n{source}", quirk.name())
        }
        None => source,
    };
    let source = match lane.test_target() {
        TestTarget::WasmJs | TestTarget::WasmWasi => {
            match krusty::conformance::with_wasm_additional_sources(&source, file) {
                Ok(prepared) => prepared,
                Err(error) => return Outcome::Harness(error),
            }
        }
        TestTarget::Jvm | TestTarget::Native => source,
    };
    if krusty::conformance::contains_directive(&source, "MODULE") {
        let prepared = krusty::conformance::prepare_test_source(&source, lane.test_target());
        let Some(mut modules) = krusty::conformance::split_modules(&prepared) else {
            return Outcome::Harness("unsupported // MODULE: shape".to_string());
        };
        if krusty::conformance::directive(&source, "WITH_COROUTINES") {
            if let Err(error) = krusty::conformance::inject_coroutine_support(
                &mut modules,
                &source,
                krusty::conformance::COROUTINE_HELPERS,
            ) {
                return Outcome::Harness(error);
            }
        }
        let units = krusty::conformance::module_units(&modules);
        if units.iter().any(|unit| !unit.java_files.is_empty()) {
            return Outcome::NotApplicable(
                "contains Java source blocks unavailable to this target",
            );
        }
        let mut emitted = BTreeSet::new();
        for unit in &units {
            if unit
                .deps
                .iter()
                .any(|dependency| !emitted.contains(dependency))
            {
                return Outcome::Harness("module dependency declared out of order".to_string());
            }
            emitted.insert(unit.name.clone());
        }
        let started = Instant::now();
        let source_route = || {
            timed(Stage::Lane, || {
                lane.compile_modules_and_run(scratch, stem, &units, &source)
            })
        };
        // kotlinc links a graph that declares a classifier in several modules through KLIBs, which
        // bind every use of its signature to one declaration. The source route has no such link,
        // so the KLIB route is this graph's verdict.
        if krusty::conformance::declares_a_classifier_in_several_units(&units) {
            return timed(Stage::Lane, || {
                lane.compile_klib_modules_and_run(scratch, stem, &units, &source)
            });
        }
        if !klib_route.enabled() {
            return source_route();
        }
        // Measured beside the KLIB route, a source-route panic becomes the same outcome the
        // corpus runner would record for it, so the case stays in both routes' comparison.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(source_route))
            .unwrap_or_else(panic_outcome);
        let source_time = started.elapsed();
        let started = Instant::now();
        // The KLIB route is measured, never ratcheted: its panic is its own outcome and
        // leaves the source route's verdict alone.
        let klib = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lane.compile_klib_modules_and_run(scratch, stem, &units, &source)
        }))
        .unwrap_or_else(panic_outcome);
        klib_route.record(
            file.to_path_buf(),
            (&result, source_time),
            (klib, started.elapsed()),
        );
        return result;
    }
    let sources = match prepare_sources(&source, stem, lane.test_target()) {
        Ok(sources) => sources,
        Err(outcome) => return outcome,
    };
    timed(Stage::Lane, || {
        lane.compile_and_run(scratch, stem, &sources, &source)
    })
}

/// The report line, in a stable machine-readable shape:
/// `<lane> conformance: scanned S, passed P, declined D, frontend F, harness H, not-applicable N,
/// compiler-panics Q, known-failures K, failed X, outside-lane E`. The `E` owned fixtures written
/// for other backends are not among the `S` scanned cases.
fn report_line(lane: &str, counts: &[(&str, usize)]) -> String {
    let fields = counts
        .iter()
        .map(|(name, count)| format!("{name} {count}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{lane} conformance: {fields}")
}

/// A deliberate local bless may replace the committed outcome inventory only after every case completed
/// without a compiler panic. Panic details are reported below before the ordinary failure
/// assertion; keeping this decision separate prevents that reporting path from publishing a
/// partial inventory.
fn may_write_blessed_expectations(bless: bool, compiler_panics: usize) -> bool {
    bless && compiler_panics == 0
}

fn record_program_failure(
    file: &Path,
    reason: String,
    expected: bool,
    known_failures: &mut Vec<(PathBuf, String)>,
    failed: &mut Vec<(PathBuf, String)>,
) {
    if expected {
        known_failures.push((file.to_path_buf(), reason));
    } else {
        failed.push((file.to_path_buf(), reason));
    }
}

/// Surface complete hidden rejection reasons for exactly the ratchet's unexpected failure keys.
/// Trace order is the compiler's case order; neither keys nor diagnostic text are reconstructed.
fn unexpected_failure_reason_report(
    traced: &[(PathBuf, String)],
    unexpected: &BTreeSet<String>,
    relative: impl Fn(&Path) -> String,
) -> String {
    traced
        .iter()
        .filter(|(file, _)| unexpected.contains(&relative(file)))
        .map(|(file, reason)| format!("  unexpected {}: {reason}\n", file.display()))
        .collect()
}

/// The panic message of a failed lane. It names every failed case and why, so the message alone
/// explains the failure. Its rows start with `-`, unlike those of the report above it.
fn failure_message(label: &str, unexpected: &str, failed: &[(PathBuf, String)]) -> String {
    let mut message = format!(
        "{} {label} conformance failure(s): every applicable non-pass must match the committed \
         expected-failure inventory, and compiler panics are never expected",
        failed.len()
    );
    let rows: String = failed
        .iter()
        .map(|(file, reason)| box_ratchet::failed_line(file, reason) + "\n")
        .collect();
    for line in unexpected.lines().chain(rows.lines()) {
        message.push_str("\n- ");
        message.push_str(line.trim());
    }
    message
}

/// A panic inside the compiler, as the outcome of the case it interrupted, attributed to the file
/// the panic hook recorded.
fn panic_outcome(panic: Box<dyn std::any::Any + Send>) -> Outcome {
    let message = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "panic".to_string());
    let origin = LAST_PANIC_FILE.with(|last| last.borrow_mut().take());
    Outcome::CompilerPanic(match origin {
        Some(origin) => format!("{message} ({origin})"),
        None => message,
    })
}

/// Run the whole corpus through `lane` and hold it to the lane's committed ratchet.
pub fn run(lane: &dyn Lane) {
    let env = |knob: &str| format!("KRUSTY_{}_{knob}", lane.env_infix());
    let label = lane.label();
    let unavailable = lane.unavailable();
    let provisioned = krusty::toolchain::box_corpus_dir().is_some();
    super::box_inventory::require_setup(unavailable.as_deref(), provisioned)
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    let corpus = krusty::toolchain::box_corpus_dir().expect("validated corpus setup");
    let files = super::box_inventory::discover(&corpus, lane.test_target())
        .unwrap_or_else(|error| panic!("{error}"));
    let relative = |file: &Path| box_ratchet::corpus_key(&corpus, file);
    let platform = lane.platform();
    let version = krusty::kotlin_version::environment_release();
    let corpus_cases: BTreeSet<String> = files.iter().map(|file| relative(file)).collect();
    // Triage knob: scan only the cases whose path contains this substring. The expected-failure
    // checks below cover the cases actually scanned, so a narrowed run stays self-consistent.
    let only = std::env::var(env("BOX_ONLY")).ok();
    let files = match &only {
        Some(pattern) => files
            .into_iter()
            .filter(|file| file.to_string_lossy().contains(pattern.as_str()))
            .collect(),
        None => files,
    };
    let limit = std::env::var(env("BOX_LIMIT"))
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(usize::MAX);
    let files = krusty::conformance::evenly_sample(files, limit);
    let full_run = only.is_none() && limit == usize::MAX;
    let bless = box_ratchet::bless_requested(
        std::env::var("KRUSTY_BLESS_BOX_EXPECTATIONS")
            .ok()
            .as_deref(),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    validate_bless(
        bless,
        full_run,
        provisioned,
        std::env::var_os("CI").is_some(),
    )
    .unwrap_or_else(|error| panic!("{error}: {label}"));
    let baseline = provisioned.then(|| box_ratchet::load(platform, version));
    let scratch = Scratch::new(platform.name());
    // Panics are recorded per case below; the default hook's backtrace spam would bury the
    // report. The hook keeps the panic's file so the case can be attributed.
    std::panic::set_hook(Box::new(|info| {
        let file = info.location().map(|location| location.file().to_string());
        LAST_PANIC_FILE.with(|last| *last.borrow_mut() = file);
    }));
    // The same worker pool shape as the JVM gate: frontend analysis dominates each case, and the
    // deep recursion of resolution wants a wide stack.
    let mut pool = rayon::ThreadPoolBuilder::new().stack_size(64 * 1024 * 1024);
    if let Some(threads) = std::env::var("KRUSTY_TEST_THREADS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
    {
        pool = pool.num_threads(threads);
    }
    let pool = pool.build().expect("build the worker pool");

    let bytes = super::box_klib_bytes::ByteRun::new(lane);
    let klib_route = KlibRoute::from_env(lane.env_infix());
    let started = Instant::now();
    let progress = super::box_lane_profile::ProgressReporter::new(
        lane.label(),
        files.len(),
        Duration::from_secs(60),
    );
    let timed_outcomes: Vec<((&PathBuf, Outcome), Duration)> = pool.install(|| {
        files
            .par_iter()
            .map(|file| {
                let case_started = Instant::now();
                let _case_progress = progress.start_case(relative(file));
                // A panic inside the compiler is a failure of THAT case, recorded like any other
                // so one bug does not hide the picture for the rest of the corpus; the test still
                // fails.
                let capture = bytes.capture();
                let source = std::fs::read_to_string(file);
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &source {
                        Ok(source) => outcome(lane, &klib_route, &scratch.0, file, source),
                        Err(error) => Outcome::Harness(format!("reading case: {error}")),
                    }))
                    .unwrap_or_else(panic_outcome);
                bytes.record(
                    lane,
                    file,
                    source.as_ref().map(String::as_str),
                    &result,
                    capture,
                );
                ((file, result), case_started.elapsed())
            })
            .collect()
    });
    drop(progress);
    let wall = started.elapsed();
    let case_times = timed_outcomes
        .iter()
        .map(|((file, _), time)| (relative(file), *time))
        .collect::<Vec<_>>();
    let timing = super::box_lane_profile::timing_report(
        wall,
        pool.current_num_threads(),
        &case_times,
        super::box_lane_profile::stage_times(),
    );
    let outcomes = timed_outcomes
        .into_iter()
        .map(|(outcome, _)| outcome)
        .collect::<Vec<_>>();
    // Compilation is finished. Restore ordinary panic reporting before validating outcomes:
    // an owned fatal outcome or a broken inventory must remain visible, not fail silently under
    // the compiler-only hook.
    let _ = std::panic::take_hook();

    let mut passed = 0usize;
    let mut frontend = 0usize;
    let mut declined: BTreeMap<String, usize> = BTreeMap::new();
    let mut frontend_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut harness_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut not_applicable: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut traced: Vec<(PathBuf, String)> = Vec::new();
    let mut compiler_panics: Vec<(PathBuf, String)> = Vec::new();
    let mut known_failures: Vec<(PathBuf, String)> = Vec::new();
    let mut failed: Vec<(PathBuf, String)> = Vec::new();
    let mut current = BTreeMap::new();
    let (outcomes, outside) = within_lane(outcomes);
    let scanned = outcomes.len();
    let applicable = applicable_cases(&outcomes);
    // Every owned fatal outcome is reported together: a lane that newly disagrees with its
    // platform's kotlinc on several programs names all of them in one run.
    let fatal = outcomes
        .iter()
        .filter_map(|(file, result)| checked_outcome(file, result).err())
        .collect::<Vec<_>>();
    assert!(
        fatal.is_empty(),
        "{} owned box case(s) have fatal outcomes:\n{}",
        fatal.len(),
        fatal.join("\n")
    );
    for (file, result) in outcomes {
        let relative = relative(file);
        let observed = match result {
            Outcome::SourceExcluded(_) => box_ratchet::source_exclusion(version, &corpus, file),
            _ => checked_outcome(file, &result).expect("fatal outcomes were reported above"),
        };
        assert!(
            current.insert(relative.clone(), observed).is_none(),
            "corpus contains the duplicate path {relative:?}"
        );
        match result {
            Outcome::Pass => passed += 1,
            Outcome::Frontend(reason) => {
                frontend += 1;
                // Traced beside the declines: a ranked reason with no case behind it cannot be
                // reproduced. Kept VERBATIM, unlike a decline: almost every one of these is an
                // unresolved reference, and there the name is the whole of the information.
                traced.push((file.clone(), reason.clone()));
                *frontend_reasons.entry(reason).or_default() += 1;
            }
            Outcome::CompilerPanic(reason) => {
                compiler_panics.push((file.clone(), reason.clone()));
                failed.push((file.clone(), format!("compiler panic: {reason}")));
            }
            Outcome::Declined(reason) => {
                traced.push((file.clone(), reason.clone()));
                *declined.entry(reason).or_default() += 1;
            }
            Outcome::Harness(reason) => {
                traced.push((file.clone(), reason.clone()));
                *harness_reasons.entry(reason).or_default() += 1;
            }
            Outcome::NotApplicable(reason) | Outcome::SourceExcluded(reason) => {
                *not_applicable.entry(reason).or_default() += 1;
            }
            Outcome::Failed(reason) => {
                let expected = baseline
                    .as_ref()
                    .is_some_and(|baseline| baseline.failures.contains(&relative));
                record_program_failure(
                    file,
                    reason,
                    expected || bless,
                    &mut known_failures,
                    &mut failed,
                );
            }
        }
    }
    if may_write_blessed_expectations(bless, compiler_panics.len()) {
        box_ratchet::write(platform, version, &current)
            .unwrap_or_else(|error| panic!("failed to write {label} box expectations: {error}"));
    }
    let mut unexpected_failure_keys = BTreeSet::new();
    if !bless {
        if let Some(baseline) = &baseline {
            let mismatches = box_ratchet::compare(baseline, &current, &corpus_cases);
            let reasons = traced
                .iter()
                .chain(&compiler_panics)
                .chain(&known_failures)
                .chain(&failed)
                .map(|(file, reason)| (relative(file), reason.clone()))
                .collect();
            super::box_junit::report(
                platform.name(),
                &super::box_junit::Run {
                    outcomes: &current,
                    expected: baseline,
                    mismatches: &mismatches,
                    reasons: &reasons,
                    times: &case_times.iter().cloned().collect(),
                    failure_list: box_ratchet::failure_path(platform, version),
                    not_applicable_list: box_ratchet::not_applicable_path(platform, version),
                },
            );
            unexpected_failure_keys.extend(mismatches.unexpected_failures.iter().cloned());
            if !mismatches.is_empty() {
                failed.push((
                    box_ratchet::expectations_subject(platform),
                    mismatches.report(platform, version),
                ));
            }
        }
    }
    failed.sort();
    known_failures.sort();
    compiler_panics.sort();

    let declined_total: usize = declined.values().sum();
    let harness_total: usize = harness_reasons.values().sum();
    let not_applicable_total: usize = not_applicable.values().sum();
    let report = report_line(
        platform.name(),
        &[
            ("scanned", scanned),
            ("passed", passed),
            ("declined", declined_total),
            ("frontend", frontend),
            ("harness", harness_total),
            ("not-applicable", not_applicable_total),
            ("compiler-panics", compiler_panics.len()),
            ("known-failures", known_failures.len()),
            ("failed", failed.len()),
            ("outside-lane", outside),
        ],
    );
    eprintln!("{report} ({:.1}s)", wall.as_secs_f64());
    eprint!("{timing}");
    eprintln!(
        "{}",
        super::box_reference_classes::reference_profile(
            super::box_reference_classes::reference_stats(),
            super::common::kotlinc_server::kotlinc_server_stats(),
        )
    );
    let unexpected_reasons =
        unexpected_failure_reason_report(&traced, &unexpected_failure_keys, relative);
    eprint!("{unexpected_reasons}");
    if let Ok(path) = std::env::var(env("BOX_KLIB_ROUTE_REPORT")) {
        std::fs::write(path, klib_route.rows(relative))
            .unwrap_or_else(|error| panic!("failed to write {label} KLIB route report: {error}"));
    }
    if let Some(parity) = klib_route.report(platform.name(), relative) {
        eprint!("{parity}");
    }

    // Triage: name the cases behind one decline reason, so a line in the table below can be
    // followed back to the source that produced it.
    if let Ok(pattern) = std::env::var(env("BOX_TRACE")) {
        for (file, reason) in &traced {
            if reason.contains(&pattern) {
                eprintln!("  traced {}: {reason}", file.display());
            }
        }
    }

    // A changed non-pass needs its case-specific cause, not only the ranked totals. Keep this
    // separate from `failed`: the ratchet already records the mismatch and owns its accounting.
    if let Some(baseline) = baseline.as_ref().filter(|_| !bless) {
        for (file, reason) in &traced {
            if !baseline.failures.contains(&relative(file)) {
                eprintln!("  unexpected non-pass {}: {reason}", file.display());
            }
        }
    }

    // What the FRONTEND refuses. Every case here is core work — nothing about it is this
    // backend's — and every backend would gain from it, which is why it is ranked beside the
    // declines rather than left as a single number.
    let mut frontend_ranked: Vec<(&String, &usize)> = frontend_reasons.iter().collect();
    frontend_ranked.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (reason, count) in frontend_ranked.iter().take(60) {
        eprintln!("  frontend {count:>5}  {reason}");
    }

    // The backlog: what the generator declines, most frequent first.
    let mut reasons: Vec<(&String, &usize)> = declined.iter().collect();
    reasons.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (reason, count) in reasons.iter().take(40) {
        eprintln!("  declined {count:>5}  {reason}");
    }
    for (reason, count) in &harness_reasons {
        eprintln!("  harness {count:>5}  {reason}");
    }
    for (reason, count) in &not_applicable {
        eprintln!("  not applicable {count:>5}  {reason}");
    }
    if let Ok(path) = std::env::var(env("CONFORMANCE_REPORT")) {
        std::fs::write(
            path,
            super::common::conformance_report::count_report(passed as u64, applicable as u64),
        )
        .unwrap_or_else(|error| panic!("failed to write {label} conformance report: {error}"));
    }

    for (file, reason) in &compiler_panics {
        eprintln!("  compiler panic {}: {reason}", file.display());
    }
    for (file, reason) in &known_failures {
        eprintln!("  known failure {}: {reason}", file.display());
    }
    for (file, reason) in &failed {
        eprintln!("{}", box_ratchet::failed_line(file, reason));
    }
    let byte_reference_failures = bytes.finish();
    for failure in &byte_reference_failures {
        eprintln!("KLIB byte reference failure {failure}");
    }
    assert!(
        failed.is_empty(),
        "{}",
        failure_message(label, &unexpected_reasons, &failed)
    );
    assert!(
        byte_reference_failures.is_empty(),
        "{} {label} KLIB byte reference failure(s): the byte score is withheld rather than \
         computed over fewer cases",
        byte_reference_failures.len()
    );
}

#[cfg(unix)]
fn executable_script(scratch: &Scratch, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = scratch.0.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write runner fixture");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("make runner fixture executable");
    path
}

#[test]
fn source_sets_split_files_and_receive_runner_helpers() {
    let sources = prepare_sources(
        "// WITH_COROUTINES\n// FILE: lib.kt\nfun answer() = \"OK\"\n\
         // FILE: main.kt\nfun box() = answer()\n",
        "fallback",
        TestTarget::Native,
    )
    .expect("Kotlin-only multi-file source set");
    assert_eq!(
        sources
            .iter()
            .map(|(stem, _)| stem.as_str())
            .collect::<Vec<_>>(),
        ["lib", "main", "CoroutineUtil"]
    );
    assert!(sources[2].1.contains("fun <T> runBlocking"));
}

#[test]
fn a_depends_on_source_set_enables_the_multiplatform_project_feature() {
    assert!(!module_features("", 0).has("MultiPlatformProjects"));
    assert!(module_features("", 1).has("MultiPlatformProjects"));
}

#[test]
fn a_warning_does_not_reject_a_box_case_but_an_error_does() {
    let mut diags = DiagSink::new();
    let span = krusty::diag::Span { lo: 3, hi: 4 };
    diags.warning(span, "warning only");
    assert_eq!(first_error(&diags, 0).map(|diag| diag.msg.as_str()), None);

    let error_start = diags.diags.len();
    diags.error(span, "frontend rejection");
    assert_eq!(
        first_error(&diags, 0).map(|diag| (diag.severity, diag.msg.as_str())),
        Some((Severity::Error, "frontend rejection"))
    );
    assert_eq!(
        first_error(&diags, error_start).map(|diag| diag.msg.as_str()),
        Some("frontend rejection")
    );
}

#[test]
fn blessing_is_a_deliberate_local_full_corpus_operation() {
    assert_eq!(validate_bless(false, false, false, true), Ok(()));
    assert_eq!(validate_bless(true, true, true, false), Ok(()));
    assert!(validate_bless(true, false, true, false).is_err());
    assert!(validate_bless(true, true, false, false).is_err());
    assert!(validate_bless(true, true, true, true).is_err());
}

#[test]
fn an_unexpected_program_failure_preserves_its_case_and_complete_reason() {
    let file = Path::new("regressions/linkFailure.kt");
    let reason = "link: symbol `declared_function` is defined twice\nfirst.o and second.o";
    let mut known = Vec::new();
    let mut failed = Vec::new();
    record_program_failure(file, reason.to_string(), false, &mut known, &mut failed);
    assert_eq!(known, Vec::new());
    assert_eq!(failed, [(file.to_path_buf(), reason.to_string())]);

    known.clear();
    failed.clear();
    record_program_failure(file, reason.to_string(), true, &mut known, &mut failed);
    assert_eq!(known, [(file.to_path_buf(), reason.to_string())]);
    assert_eq!(failed, Vec::new());
}

#[test]
fn unexpected_rejection_reporting_uses_exact_ratchet_keys_and_preserves_diagnostic_order() {
    let known = "regressions/a.kt.extra".to_string();
    let first = "regressions/z.kt".to_string();
    let second = "regressions/a.kt".to_string();
    let expected = box_ratchet::Baseline {
        failures: BTreeSet::from([known.clone()]),
        not_applicable: BTreeSet::new(),
    };
    let current = BTreeMap::from([
        (known.clone(), box_ratchet::Outcome::Fail),
        (first.clone(), box_ratchet::Outcome::Fail),
        (second.clone(), box_ratchet::Outcome::Fail),
    ]);
    let cases = current.keys().cloned().collect();
    let mismatches = box_ratchet::compare(&expected, &current, &cases);
    assert_eq!(
        mismatches.unexpected_failures,
        BTreeSet::from([first, second])
    );
    let traced = [
        (
            PathBuf::from("/corpus/regressions/a.kt.extra"),
            "known rejection".to_string(),
        ),
        (
            PathBuf::from("/corpus/regressions/z.kt"),
            "z.kt:2:3: unresolved reference\nz.kt:4:5: second diagnostic".to_string(),
        ),
        (
            PathBuf::from("/corpus/regressions/a.kt"),
            "the checked operation `SelectedCall`".to_string(),
        ),
    ];
    assert_eq!(
        unexpected_failure_reason_report(&traced, &mismatches.unexpected_failures, |file| file
            .strip_prefix("/corpus")
            .unwrap()
            .to_string_lossy()
            .into_owned()),
        "  unexpected /corpus/regressions/z.kt: z.kt:2:3: unresolved reference\nz.kt:4:5: second diagnostic\n  unexpected /corpus/regressions/a.kt: the checked operation `SelectedCall`\n",
    );
}

#[test]
fn a_failed_lane_names_every_case_in_its_panic_message() {
    let failed = [
        (
            PathBuf::from("<wasm-js box expectations>"),
            "2 file(s) outcome changed:\n  a.kt: expected pass, got fail\n  b.kt: expected fail, got pass"
                .to_string(),
        ),
        (PathBuf::from("c.kt"), "compiler panic: index".to_string()),
    ];
    assert_eq!(
        failure_message(
            "wasm-js",
            "  unexpected /corpus/a.kt: no such call\n",
            &failed
        ),
        "2 wasm-js conformance failure(s): every applicable non-pass must match the committed \
         expected-failure inventory, and compiler panics are never expected\n\
         - unexpected /corpus/a.kt: no such call\n\
         - FAILED <wasm-js box expectations>: 2 file(s) outcome changed:\n\
         - a.kt: expected pass, got fail\n\
         - b.kt: expected fail, got pass\n\
         - FAILED c.kt: compiler panic: index",
    );
}

#[test]
fn a_bless_with_a_compiler_panic_cannot_write_expectations() {
    assert_eq!(
        [(false, 0), (false, 1), (true, 1), (true, 0),]
            .map(|(bless, compiler_panics)| may_write_blessed_expectations(bless, compiler_panics)),
        [false, false, false, true]
    );
}

#[test]
fn source_sets_do_not_flatten_java_into_kotlin() {
    assert_eq!(
        prepare_sources(
            "// FILE: J.java\nclass J {}\n// FILE: main.kt\nfun box() = \"OK\"\n",
            "fallback",
            TestTarget::Native,
        ),
        Err(Outcome::NotApplicable(
            "contains Java source blocks unavailable to this target"
        ))
    );
}

#[cfg(unix)]
#[test]
fn runner_does_not_block_on_large_stdout_or_stderr() {
    let scratch = Scratch::new("runner");
    let executable = executable_script(
        &scratch,
        "large-output",
        "i=0\nwhile [ \"$i\" -lt 20000 ]; do\n  printf '0123456789abcdef0123456789abcdef\\n'\n  printf 'fedcba9876543210fedcba9876543210\\n' >&2\n  i=$((i + 1))\ndone\nprintf 'done'",
    );

    let output = run_with_deadline(&mut Command::new(&executable), RUN_DEADLINE)
        .expect("large output must not fill a pipe and deadlock");

    assert!(
        output.stdout.len() > 600_000,
        "the complete stdout is retained"
    );
    assert!(
        output.stdout.ends_with("done"),
        "the final answer is retained"
    );
}

#[test]
fn a_missing_program_is_a_harness_error_not_a_recordable_failure() {
    let scratch = Scratch::new("missing-program");
    let missing = scratch.0.join("not-an-executable");
    let error = Command::new(&missing).output().unwrap_err();
    assert_eq!(
        run_program(&mut Command::new(&missing)),
        Outcome::Harness(format!(
            "program {missing:?}; arguments []; cwd None; {}; could not start the program: {error}",
            deadline_evidence(RUN_DEADLINE)
        ))
    );
}

#[test]
fn runner_bounds_output_while_retaining_the_verdict_tail() {
    let mut output = vec![b'x'; 80];
    output.extend_from_slice(BOX_RESULT_FRAME.as_bytes());
    output.extend_from_slice(b"OK");

    let split = 80 + BOX_RESULT_FRAME.len() / 2;
    let input =
        std::io::Cursor::new(&output[..split]).chain(std::io::Cursor::new(&output[split..]));
    let captured = output_tail_with_limit(input, 64).expect("split-frame output capture succeeds");

    assert!(captured.truncated);
    assert_eq!(captured.bytes.len(), 64);
    assert!(captured
        .bytes
        .ends_with(format!("{BOX_RESULT_FRAME}OK").as_bytes()));
    assert_eq!(captured.result_frames, 1);
}

#[test]
fn a_frame_discarded_from_the_bounded_tail_still_invalidates_the_verdict() {
    let frame = BOX_RESULT_FRAME;
    let mut output = format!("{frame}forged").into_bytes();
    output.extend(std::iter::repeat_n(b'x', 80));
    output.extend_from_slice(format!("{frame}OK").as_bytes());
    let captured = output_tail_with_limit(std::io::Cursor::new(output), 64)
        .expect("in-memory output capture succeeds");
    assert!(captured.truncated);
    assert_eq!(captured.result_frames, 2);
    assert_eq!(
        framed_outcome(ProgramOutput {
            stdout: String::from_utf8(captured.bytes).expect("ASCII fixture"),
            result_frames: captured.result_frames,
        }),
        Outcome::Failed("the program printed more than one box result frame".to_string())
    );
}

/// A deadline failure without its machine-dependent evidence, which must be there.
#[cfg(unix)]
fn ended_message(run: Result<ProgramOutput, ProgramRunError>) -> String {
    let Err(ProgramRunError::Program(report)) = run else {
        panic!("the deadline ends the program: {run:?}");
    };
    let (message, evidence) = report
        .split_once("; at the limit: ")
        .expect("the report says what the process was doing");
    assert!(evidence.contains("s of wall time"), "{evidence}");
    message.to_string()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn runner_kills_a_program_that_used_up_its_cpu_time() {
    let scratch = Scratch::new("runner");
    let executable = executable_script(
        &scratch,
        "spins",
        "printf before-timeout; printf timeout-error >&2; while :; do :; done",
    );
    let deadline = ProgramDeadline {
        cpu: Duration::from_millis(20),
        wall: Duration::from_secs(60),
    };

    assert_eq!(
        ended_message(run_with_deadline(&mut Command::new(&executable), deadline)),
        "the program did not finish within 0s of CPU time; stdout (bounded tail) \"before-timeout\"; stderr (bounded tail) \"timeout-error\""
    );
}

#[cfg(unix)]
#[test]
fn runner_waits_for_a_program_that_is_not_using_the_cpu() {
    let scratch = Scratch::new("runner");
    let executable = executable_script(&scratch, "stalls", "sleep 1; printf done");
    let deadline = ProgramDeadline {
        cpu: Duration::from_millis(300),
        wall: Duration::from_secs(60),
    };

    assert_eq!(
        run_with_deadline(&mut Command::new(&executable), deadline)
            .map(|output| output.stdout)
            .as_deref(),
        Ok("done")
    );
}

#[cfg(unix)]
#[test]
fn runner_kills_a_program_that_never_finishes_without_using_the_cpu() {
    let scratch = Scratch::new("runner");
    let executable = executable_script(&scratch, "blocks", "printf waiting; exec sleep 30");
    let deadline = ProgramDeadline {
        cpu: Duration::from_secs(10),
        wall: Duration::from_millis(100),
    };

    assert_eq!(
        ended_message(run_with_deadline(&mut Command::new(&executable), deadline)),
        "the program did not finish within 0s; stdout (bounded tail) \"waiting\"; stderr (bounded tail) \"\""
    );
}

#[test]
fn a_multiline_box_answer_cannot_hide_behind_a_final_ok_line() {
    let stdout = format!("{BOX_RESULT_FRAME}FAIL\nOK");
    assert_eq!(
        framed_outcome(complete_program_output(stdout)),
        Outcome::Failed("box() answered \"FAIL\\nOK\"".to_string())
    );
}

#[test]
fn a_box_answer_cannot_forge_success_with_an_embedded_frame() {
    let stdout = format!("{BOX_RESULT_FRAME}FAIL{BOX_RESULT_FRAME}OK");
    assert_eq!(
        framed_outcome(complete_program_output(stdout)),
        Outcome::Failed("the program printed more than one box result frame".to_string())
    );
}

#[test]
fn report_line_has_a_stable_shape() {
    assert_eq!(
        report_line("native", &[("scanned", 3), ("passed", 1)]),
        "native conformance: scanned 3, passed 1"
    );
}

#[test]
fn a_module_links_each_direct_dependency_before_that_dependency_s_own_libraries() {
    let source = "\
// MODULE: a
// FILE: a.kt
fun a() = 1
// MODULE: b(a)
// FILE: b.kt
fun b() = a()
// MODULE: c(b)
// FILE: c.kt
fun c() = b()
// MODULE: main(c)(a)
// FILE: main.kt
fun box() = \"OK\"
";
    let modules = krusty::conformance::split_modules(source).expect("valid module graph");
    let units = krusty::conformance::module_units(&modules);
    let mut generated = BTreeMap::new();
    for unit in &units[..units.len() - 1] {
        let (transitive, _) = dependency_closure(unit, &generated).expect("dependencies built");
        let archive = PathBuf::from(format!("{}.klib", unit.name));
        generated.insert(
            unit.name.clone(),
            GeneratedDependency {
                archive,
                transitive,
            },
        );
    }
    let program = units.last().expect("a final module");
    let (libraries, friends) = dependency_closure(program, &generated).expect("dependencies built");
    // The first library that provides a signature wins, so a module's own dependency must precede
    // the libraries it reached only through that dependency.
    assert_eq!(
        libraries,
        ["c.klib", "b.klib", "a.klib"].map(PathBuf::from).to_vec()
    );
    assert_eq!(friends, vec![PathBuf::from("a.klib")]);
}
