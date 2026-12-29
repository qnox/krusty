//! Extension **registration** — the layer that records which compiler plugins krusty knows about *in
//! general*, independent of any one compilation. This mirrors kotlinc's two-level model:
//!
//!   1. REGISTRATION (this module) — like a plugin's `CompilerPluginRegistrar` declaring its
//!      extensions to the compiler. krusty's registry maps a kotlinc plugin id to either a NATIVE
//!      reimplementation (an `IrPlugin` it runs in-process) or a CODEGEN HOST (KSP, run via sidecar).
//!   2. ACTIVATION (`cli::PluginConfig`) — the per-compilation `-Xplugin`/`-P` switches that turn
//!      registered extensions on for *this* unit, with options.
//!
//! `resolve` joins the two: registry × per-unit config → the plugins to actually run, plus
//! **diagnostics** that make krusty's behavior reliable as a drop-in:
//!
//!   - a NATIVE-reimplemented plugin (serialization) → INFO that krusty substitutes its own
//!     ABI-matched implementation and does NOT execute the supplied JVM compiler-plugin jar (krusty
//!     cannot run FIR/IR plugins);
//!   - a HOSTED plugin (KSP) → INFO that the real jar runs via the sidecar — or an ERROR from a driver
//!     that has no codegen host (the kotlinc-compatible command line), which would otherwise drop the
//!     plugin's generated code;
//!   - kotlinc's default scripting plugin (which the Kotlin Gradle plugin passes on every JVM
//!     compile) → nothing: it acts only on script sources, which krusty does not compile;
//!   - kapt's plugin without options (the Kotlin Gradle plugin passes its jar to every compile of a
//!     kapt project) → nothing: it acts only once its options configure stubs or processing; with
//!     options → ERROR, as below;
//!   - a PARTIALLY reimplemented plugin (Compose, assignment) → INFO for a compilation, which runs the native
//!     pass and fails on any construct the pass does not cover yet, and a REFUSAL for `krusty
//!     refusals`, so a build still hands such a module to kotlinc;
//!   - an `-Xplugin` jar krusty neither reimplements nor can host (any third-party FIR/IR plugin)
//!     → ERROR. Silently ignoring it would emit wrong bytecode, so a drop-in must fail loudly.

use crate::compilation_target::CompilationTarget;
use crate::plugins::atomicfu::AtomicfuPlugin;
use crate::plugins::cli::{
    PluginConfig, PluginOption, ALLOPEN_PLUGIN_ID, ASSIGNMENT_PLUGIN_ID, ATOMICFU_PLUGIN_ID,
    COMPOSE_PLUGIN_ID, KAPT_PLUGIN_ID, KSP_PLUGIN_ID, NOARG_PLUGIN_ID, PARCELIZE_PLUGIN_ID,
    POWER_ASSERT_PLUGIN_ID, SAM_WITH_RECEIVER_PLUGIN_ID, SCRIPTING_PLUGIN_ID,
    SERIALIZATION_PLUGIN_ID,
};
use crate::plugins::compose::{ComposeOptions, ComposePlugin};
use crate::plugins::convention::ConventionInstance;
use crate::plugins::parcelize::ParcelizePlugin;
use crate::plugins::plugin_order::{self, PluginOrderConstraint, PluginOrderCycle};
use crate::plugins::powerassert::PowerAssertPlugin;
use crate::plugins::serialization::{SerializationAbi, SerializationPlugin};
use crate::plugins::{IrPlugin, PluginHost};

/// Per-compilation context handed to a native extension's builder.
pub struct Activation<'a> {
    pub config: &'a PluginConfig,
    /// `-classpath` jars — a native plugin reads its target runtime version from here (drop-in: no flag).
    pub classpath: &'a [String],
    pub module_name: &'a str,
    /// Whether the driver resolving this compilation runs codegen hosts (KSP). One that does not must
    /// refuse a hosted plugin instead of reporting it hosted and dropping its generated sources.
    pub codegen_host: bool,
    /// Which plugin jars the driver resolving this compilation runs in a module-IR host.
    pub module_ir_host: ModuleIrHost,
    /// The Kotlin releases whose bundled compiler plugins krusty reproduces: the driver's supported
    /// reference versions. A native extension activated by a jar of another release is refused.
    pub reproduced_releases: &'a [&'a str],
}

/// The plugin jars a driver runs in a module-IR host: a process that loads a compiler-plugin jar
/// and transforms the module's IR through the plugin API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleIrHost {
    /// The driver runs no host. A jar krusty does not implement is refused instead of dropping
    /// what it generates.
    Absent,
    /// The host runs the jars krusty does not implement, and a plugin's own jar where krusty's
    /// pass covers only part of it ([`ExtensionKind::PartialNativeWithoutHost`]).
    Unsubstituted,
    /// The host runs every plugin jar, including those krusty reimplements, so none of krusty's
    /// own passes answers: what a measurement of the real plugins under the host compiles with.
    EveryPlugin,
}

impl ModuleIrHost {
    /// Whether a registered extension of `kind` answers for itself under this host.
    fn leaves_to_krusty(self, kind: &ExtensionKind) -> bool {
        !matches!(
            (self, kind),
            (
                Self::Unsubstituted,
                ExtensionKind::PartialNativeWithoutHost(_)
            ) | (
                Self::EveryPlugin,
                ExtensionKind::Native(_)
                    | ExtensionKind::PartialNative(_)
                    | ExtensionKind::PartialNativeWithoutHost(_),
            )
        )
    }
}

/// A plugin jar the driver's module-IR host runs, and the registrars of it the host runs.
///
/// The registrars are only those no registered extension answers to. A registrar krusty
/// substitutes natively is left out, so a bundle jar never runs its substituted plugin twice: the
/// host must load exactly [`HostedJar::registrars`] from the jar and no other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedJar {
    pub jar: String,
    pub registrars: Vec<String>,
}

/// Builds the native `IrPlugin` for an extension, configured from the activation context. The
/// options are the ones configuring that extension, from either syntax.
type NativeBuilder =
    fn(&Activation, &[PluginOption], Option<CompilationTarget>) -> Box<dyn IrPlugin>;

/// What a registered extension *is* to krusty.
pub enum ExtensionKind {
    /// krusty reimplements it natively as an in-process IR pass (FIR/IR plugins it can't run as jars).
    Native(NativeBuilder),
    /// krusty reimplements part of it natively. A compilation runs the pass, which rejects every
    /// construct it does not cover yet; a build asking which compilations krusty takes is refused
    /// one that requests it, so the build compiles it with kotlinc until the coverage is complete.
    PartialNative(NativeBuilder),
    /// A [`ExtensionKind::PartialNative`] pass that covers less than the plugin itself: a driver
    /// with a module-IR host runs the plugin's own jar, and the pass takes it only where there is
    /// no host.
    PartialNativeWithoutHost(NativeBuilder),
    /// krusty hosts the real plugin out-of-process (codegen-only: KSP/APT).
    CodegenHost,
    /// The plugin acts only on Kotlin script sources, which krusty does not compile, so requesting
    /// it changes nothing for the `.kt` sources krusty does: kotlinc's default scripting plugin.
    ScriptsOnly,
    /// The plugin acts only once its own `-P` options configure it, and krusty implements none of
    /// that action. kapt's registrar adds stub generation and annotation processing only when its
    /// options are set; the Kotlin Gradle plugin sets them on kapt's own tasks and never on the
    /// compile after them, which only carries kapt's jar.
    ConfiguredOnly,
}

/// One known extension: the kotlinc plugin id it answers to, the registrar class its jar declares,
/// and how krusty realizes it.
pub struct RegisteredExtension {
    pub plugin_id: &'static str,
    /// The class a plugin jar names in its registrar service file (see [`declared_registrars`]).
    /// kotlinc finds a plugin's entry point through that file, whatever the jar is called, so krusty
    /// recognizes the jar the same way.
    pub registrar: &'static str,
    pub kind: ExtensionKind,
    /// The `-P plugin:<id>:<key>=…` keys the plugin's command-line processor accepts, where krusty
    /// checks them as kotlinc does; `None` where it leaves them to the extension.
    pub option_keys: Option<&'static [&'static str]>,
    /// Settings of a declared option whose behaviour krusty does not implement. Each one fails the
    /// compile instead of silently producing other code than kotlinc.
    pub unimplemented_options: &'static [(&'static str, OptionSetting)],
}

/// Which values of one option an [`RegisteredExtension::unimplemented_options`] entry refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionSetting {
    /// This exact value, as kotlinc's processors compare them (no-arg runs initializers only for
    /// `invokeInitializers=true`, not `TRUE`).
    Exactly(&'static str),
    /// Any nonempty value: the option asks for something krusty does not produce at all (a report
    /// directory, for example).
    NonEmpty,
}

impl OptionSetting {
    fn matches(self, value: &str) -> bool {
        match self {
            Self::Exactly(refused) => value == refused,
            Self::NonEmpty => !value.is_empty(),
        }
    }
}

/// The service files through which a jar declares a compiler plugin to kotlinc's `ServiceLoader`:
/// the current `CompilerPluginRegistrar`, and the legacy `ComponentRegistrar` that KSP1 still uses.
const K2_REGISTRAR_SERVICE: &str =
    "META-INF/services/org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar";
const LEGACY_REGISTRAR_SERVICE: &str =
    "META-INF/services/org.jetbrains.kotlin.compiler.plugin.ComponentRegistrar";

fn parse_registrar_entries(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|class| !class.is_empty())
        .map(String::from)
        .collect()
}

fn declared_registrars_by_kind(entry: &str) -> Option<(Vec<String>, Vec<String>)> {
    use std::io::Read;
    let path = std::path::Path::new(entry);
    let mut k2_services = String::new();
    let mut legacy_services = String::new();
    if path.is_dir() {
        if let Ok(text) = std::fs::read_to_string(path.join(K2_REGISTRAR_SERVICE)) {
            k2_services = text;
        }
        if let Ok(text) = std::fs::read_to_string(path.join(LEGACY_REGISTRAR_SERVICE)) {
            legacy_services = text;
        }
    } else {
        let mut archive = crate::archive::open_file(std::fs::File::open(path).ok()?).ok()?;
        if let Ok(mut file) = archive.by_name(K2_REGISTRAR_SERVICE) {
            file.read_to_string(&mut k2_services).ok()?;
        }
        if let Ok(mut file) = archive.by_name(LEGACY_REGISTRAR_SERVICE) {
            file.read_to_string(&mut legacy_services).ok()?;
        };
    }
    Some((
        parse_registrar_entries(&k2_services),
        parse_registrar_entries(&legacy_services),
    ))
}

/// The registrar classes a plugin classpath entry (a jar or a directory) declares, or `None` when it
/// cannot be read as either. An entry that declares none holds no plugin — a plugin's dependency, say —
/// and kotlinc loads nothing from it.
pub fn declared_registrars(entry: &str) -> Option<Vec<String>> {
    let (k2, legacy) = declared_registrars_by_kind(entry)?;
    Some(k2.into_iter().chain(legacy).collect())
}

/// The release a plugin classpath entry declares as its manifest's `Implementation-Version`, e.g.
/// `2.4.21-release-377` for the serialization plugin kotlinc 2.4.21 ships. A plugin bundled with
/// kotlinc changes with each kotlinc release, so a native reimplementation reproduces only the
/// plugins of the releases krusty supports (see [`reproduces_plugin_release`]).
pub fn declared_release(entry: &str) -> Option<String> {
    use std::io::Read;
    const MANIFEST: &str = "META-INF/MANIFEST.MF";
    let path = std::path::Path::new(entry);
    let manifest = if path.is_dir() {
        std::fs::read_to_string(path.join(MANIFEST)).ok()?
    } else {
        let mut archive = crate::archive::open_file(std::fs::File::open(path).ok()?).ok()?;
        let mut file = archive.by_name(MANIFEST).ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        text
    };
    manifest.lines().find_map(|line| {
        let value = line.strip_prefix("Implementation-Version:")?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Whether `release`, a jar's [`declared_release`], is one of the `reproduced` releases. kotlinc's own
/// build number (`-release-377`) is not part of the release; any other qualifier is.
fn reproduces_plugin_release(release: &str, reproduced: &[&str]) -> bool {
    let release = match release.rsplit_once("-release-") {
        Some((release, build))
            if !build.is_empty() && build.bytes().all(|b| b.is_ascii_digit()) =>
        {
            release
        }
        _ => release,
    };
    reproduced.contains(&release)
}

/// A diagnostic emitted while resolving plugins for a compilation. The driver forwards these to the
/// normal `DiagSink`; `is_error()` ones must fail the compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginDiagnostic {
    /// krusty ran its native implementation instead of the supplied JVM compiler-plugin jar.
    NativeSubstitution {
        plugin_id: String,
        jar: Option<String>,
    },
    /// krusty will host the real plugin via the sidecar.
    Hosted { plugin_id: String },
    /// The jar declares a plugin krusty does not implement, which the driver's module-IR host runs.
    HostedModuleIr { jar: String },
    /// A codegen-host plugin requested from a driver that runs no codegen host — hard error.
    HostUnavailable { plugin_id: String },
    /// A plugin krusty can neither reimplement nor host — hard error. `plugin` is the offending
    /// `-Xplugin` jar path, or `plugin id '<id>'` when activated only via `-P` with no jar.
    Unsupported { plugin: String },
    /// A `-P` key the plugin's command-line processor does not declare — kotlinc's own error.
    UnsupportedOption { option: PluginOption },
    /// A declared option setting krusty's native implementation does not honour yet — hard error.
    UnimplementedOption { option: PluginOption },
    /// `-Xcompiler-plugin-order` constraints that order a plugin set's plugins in a cycle —
    /// kotlinc's own error.
    OrderCycle(PluginOrderCycle),
    /// An `-Xcompiler-plugin-order` value kotlinc cannot parse — its own error, reported before any
    /// plugin is loaded.
    UnparsedOrderConstraint { message: String },
    /// The compiler-plugin jar comes from a Kotlin release krusty does not reproduce — hard error.
    /// Its checkers and generated code follow that release, so substituting the supported release's
    /// implementation would silently report and generate what that jar does not.
    UnsupportedRelease {
        plugin_id: String,
        jar: String,
        release: String,
        /// The releases krusty does reproduce ([`Activation::reproduced_releases`]).
        reproduced: Vec<String>,
    },
    /// krusty substitutes a native pass that covers only part of what the plugin generates. Not an
    /// error for a compilation, which rejects an uncovered construct itself as a plugin refusal
    /// (`DiagnosticKind::PluginRefusal`) that a build can hand to kotlinc.
    PartialSubstitution { plugin_id: String },
}

impl PluginDiagnostic {
    pub fn is_error(&self) -> bool {
        matches!(
            self,
            PluginDiagnostic::Unsupported { .. }
                | PluginDiagnostic::UnsupportedRelease { .. }
                | PluginDiagnostic::HostUnavailable { .. }
                | PluginDiagnostic::UnsupportedOption { .. }
                | PluginDiagnostic::UnimplementedOption { .. }
                | PluginDiagnostic::OrderCycle(_)
                | PluginDiagnostic::UnparsedOrderConstraint { .. }
        )
    }

    pub fn message(&self) -> String {
        match self {
            PluginDiagnostic::NativeSubstitution { plugin_id, jar } => format!(
                "krusty: '{plugin_id}' is handled by krusty's built-in, ABI-matched implementation; \
                 the supplied compiler-plugin jar{} is not executed (krusty cannot run JVM FIR/IR \
                 plugins and substitutes a native pass).",
                jar.as_deref().map(|j| format!(" '{j}'")).unwrap_or_default()
            ),
            PluginDiagnostic::Hosted { plugin_id } => {
                format!("krusty: hosting '{plugin_id}' via the KSP sidecar (the real plugin runs unmodified).")
            }
            PluginDiagnostic::HostedModuleIr { jar } => format!(
                "krusty: '{jar}' declares a compiler plugin krusty does not implement; the module-IR \
                 host runs it unmodified."
            ),
            PluginDiagnostic::HostUnavailable { plugin_id } => format!(
                "krusty: '{plugin_id}' runs only through krusty's codegen host, which this driver \
                 does not start. Ignoring it would silently drop the code it generates, so this is \
                 an error — run the processor as its own step and compile its generated sources, or \
                 compile this module with kotlinc."
            ),
            PluginDiagnostic::Unsupported { plugin } => format!(
                "krusty: unsupported compiler plugin '{plugin}': krusty has no native implementation \
                 for it and cannot host FIR/IR compiler plugins (only codegen processors via KSP). \
                 Ignoring it would silently produce wrong output, so this is an error — remove the \
                 plugin or compile this module with kotlinc."
            ),
            PluginDiagnostic::UnsupportedRelease {
                plugin_id,
                jar,
                release,
                reproduced,
            } => format!(
                "krusty: the '{plugin_id}' compiler-plugin jar '{jar}' is from Kotlin {release}, \
                 which krusty does not reproduce (supported: {}). Use the plugin jar of a supported \
                 Kotlin release, or compile this module with kotlinc.",
                reproduced.join(", ")
            ),
            PluginDiagnostic::UnsupportedOption { option } => format!(
                "unsupported plugin option: {}:{}={}",
                option.id, option.key, option.value
            ),
            PluginDiagnostic::OrderCycle(cycle) => cycle.message(),
            PluginDiagnostic::UnparsedOrderConstraint { message } => message.clone(),
            PluginDiagnostic::PartialSubstitution { plugin_id } => format!(
                "krusty: '{plugin_id}' is only partly implemented by krusty's built-in \
                 implementation; a module that uses what it does not cover yet fails to compile."
            ),
            PluginDiagnostic::UnimplementedOption { option } => format!(
                "krusty: plugin option {}:{}={} is not implemented by krusty's built-in \
                 implementation; remove it or compile this module with kotlinc.",
                option.id, option.key, option.value
            ),
        }
    }
}

/// The native extensions ONE compilation runs. It is resolved once — from the registry and the unit's
/// `-Xplugin`/`-P` switches, or chosen explicitly by an embedder — and every phase that hosts a native
/// plugin (signature collection, body checking, the backend) builds its [`PluginHost`] from this one
/// value, so the phases cannot disagree about what is active.
///
/// Empty by default: kotlinc synthesizes nothing for a plugin it was not given, so neither does krusty.
#[derive(Clone, Debug, Default)]
pub struct NativePlugins {
    enabled: Vec<EnabledNative>,
    config: PluginConfig,
    classpath: Vec<String>,
    /// The compilation these extensions were stamped for. A plugin reads it when it selects a
    /// target representation.
    compilation_target: Option<CompilationTarget>,
    /// Plugins the driver hosts outside the compiler whose status transformers the frontend asks.
    status_plugin: Option<std::sync::Arc<dyn krusty_plugin_api::fir::DeclarationStatusPlugin>>,
    /// The questions the frontend asks the FIR extensions of those plugins.
    hosted_queries: Option<super::hosted_queries::HostedQueries>,
}

#[derive(Clone, Debug)]
struct EnabledNative {
    plugin_id: &'static str,
    build: NativeBuilder,
    /// The options configuring this extension ([`PluginConfig::options_for`]).
    options: Vec<PluginOption>,
}

impl NativePlugins {
    /// No native extension. `const` so a caller without a compilation can borrow a shared static.
    pub const fn none() -> NativePlugins {
        NativePlugins {
            enabled: Vec::new(),
            config: PluginConfig::none(),
            classpath: Vec::new(),
            compilation_target: None,
            status_plugin: None,
            hosted_queries: None,
        }
    }

    /// Ask `plugin`'s status transformers about every declaration this compilation publishes.
    pub fn with_status_plugin(
        self,
        plugin: std::sync::Arc<dyn krusty_plugin_api::fir::DeclarationStatusPlugin>,
    ) -> Self {
        Self {
            status_plugin: Some(plugin),
            ..self
        }
    }

    /// Asks `plugin`'s FIR extensions the questions the frontend has for them.
    pub fn with_query_plugin(
        self,
        plugin: std::sync::Arc<dyn krusty_plugin_api::fir::FirQueryPlugin>,
    ) -> Self {
        Self {
            hosted_queries: Some(super::hosted_queries::HostedQueries::new(plugin)),
            ..self
        }
    }

    pub(crate) fn hosted_queries(&self) -> Option<&super::hosted_queries::HostedQueries> {
        self.hosted_queries.as_ref()
    }

    /// The function type kinds the hosted plugins register.
    pub(crate) fn function_type_kinds(&self) -> super::function_type_kinds::FunctionTypeKinds {
        self.hosted_queries
            .as_ref()
            .map(super::hosted_queries::HostedQueries::function_type_kinds)
            .unwrap_or_default()
    }

    pub(crate) fn status_plugin(
        &self,
    ) -> Option<&dyn krusty_plugin_api::fir::DeclarationStatusPlugin> {
        self.status_plugin.as_deref()
    }

    /// Record the compilation these extensions run in, so a plugin can select its target
    /// representation.
    pub fn with_compilation_target(self, target: CompilationTarget) -> Self {
        Self {
            compilation_target: Some(target),
            ..self
        }
    }

    pub fn is_empty(&self) -> bool {
        self.enabled.is_empty()
    }

    /// The kotlinc plugin ids of the enabled extensions, in registration order.
    pub fn plugin_ids(&self) -> Vec<&'static str> {
        self.enabled.iter().map(|native| native.plugin_id).collect()
    }

    /// Whether an enabled plugin [passes the default mask of a transformed library
    /// entry](IrPlugin::passes_transformed_entry_defaults).
    pub fn passes_transformed_entry_defaults(
        &self,
        module_name: &str,
        entry: &super::TransformedEntry<'_>,
    ) -> bool {
        !self.enabled.is_empty()
            && self
                .host(module_name)
                .passes_transformed_entry_defaults(entry)
    }

    /// The functions whose overloads the enabled plugins of module `module_name` choose among.
    pub fn runtime_overload_requirements(
        &self,
        module_name: &str,
    ) -> Vec<crate::plugins::runtime_declarations::RuntimeOverloads> {
        if self.is_empty() {
            return Vec::new();
        }
        self.host(module_name).runtime_overload_requirements()
    }

    /// The runtime functions the enabled plugins of module `module_name` may call.
    pub fn runtime_requirements(
        &self,
        module_name: &str,
    ) -> Vec<crate::plugins::runtime_declarations::RuntimeRequirement> {
        if self.is_empty() {
            return Vec::new();
        }
        self.host(module_name).runtime_requirements()
    }

    /// Build this compilation's plugin host. `module_name` reaches plugins whose output is
    /// module-mangled (serialization's `write$Self$<module>`).
    pub fn host(&self, module_name: &str) -> PluginHost {
        let activation = Activation {
            config: &self.config,
            classpath: &self.classpath,
            module_name,
            codegen_host: false,
            module_ir_host: ModuleIrHost::Absent,
            reproduced_releases: &[],
        };
        let mut host = PluginHost::new();
        host.set_function_type_kinds(self.function_type_kinds());
        for native in &self.enabled {
            host.register((native.build)(
                &activation,
                &native.options,
                self.compilation_target,
            ));
        }
        host
    }
}

/// The plugins to actually run for a compilation, plus the diagnostics describing what krusty did.
pub struct Resolved {
    pub native: NativePlugins,
    pub ksp_active: bool,
    /// The plugin jars, in request order, that declare a plugin neither reimplemented nor
    /// substituted: the driver's module-IR host loads them. Empty where the driver runs no such host.
    pub hosted_jars: Vec<HostedJar>,
    /// Legacy `-P plugin:<id>:<key>=<value>` options destined for the hosted jars (excluding
    /// options whose plugin id belongs to a registered native/builtin extension).
    pub hosted_options: Vec<String>,
    pub diagnostics: Vec<PluginDiagnostic>,
}

impl Resolved {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.is_error())
    }
}

fn build_compose(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ComposePlugin::new(ComposeOptions::from_options(options)))
}

/// Build the native serialization plugin, reading its target ABI from the classpath runtime jar.
fn build_serialization(
    act: &Activation,
    _options: &[PluginOption],
    target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    let abi = SerializationAbi::from_classpath(act.classpath).unwrap_or_default();
    Box::new(SerializationPlugin::new(abi, act.module_name.to_string()).for_target(target))
}

/// Build the native all-open plugin from the compilation's options for it.
fn build_allopen(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ConventionInstance::new(
        &krusty_plugin_allopen::PLUGIN,
        options,
    ))
}

/// Build the native no-arg plugin from the compilation's options for it.
fn build_noarg(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ConventionInstance::new(
        &krusty_plugin_noarg::PLUGIN,
        options,
    ))
}

/// Build the native sam-with-receiver plugin from the compilation's options for it.
fn build_sam_with_receiver(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ConventionInstance::new(
        &krusty_plugin_sam_with_receiver::PLUGIN,
        options,
    ))
}

/// Build the native atomicfu plugin. Its registrar declares no command-line processor, so it has
/// no options.
fn build_atomicfu(
    _act: &Activation,
    _options: &[PluginOption],
    target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(AtomicfuPlugin::new(target))
}

/// Build the native Parcelize plugin from the compilation's options for it.
fn build_parcelize(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ParcelizePlugin::from_options(options))
}

/// Build the native Power-Assert plugin from the compilation's options for it.
fn build_powerassert(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(PowerAssertPlugin::from_options(options))
}

/// Build the native assignment plugin from the compilation's options for it.
fn build_assignment(
    _act: &Activation,
    options: &[PluginOption],
    _target: Option<CompilationTarget>,
) -> Box<dyn IrPlugin> {
    Box::new(ConventionInstance::new(
        &krusty_plugin_assignment::PLUGIN,
        options,
    ))
}

/// The set of extensions krusty knows about — independent of any compilation.
#[derive(Default)]
pub struct PluginRegistry {
    extensions: Vec<RegisteredExtension>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The extensions krusty ships with: serialization, all-open, no-arg and sam-with-receiver
    /// (native reimplementations) and KSP (codegen host).
    pub fn with_builtins() -> Self {
        let mut r = Self::new();
        r.register(RegisteredExtension {
            plugin_id: SERIALIZATION_PLUGIN_ID,
            registrar: "org.jetbrains.kotlinx.serialization.compiler.extensions.SerializationComponentRegistrar",
            kind: ExtensionKind::Native(build_serialization),
            option_keys: None,
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: ALLOPEN_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.allopen.AllOpenComponentRegistrar",
            kind: ExtensionKind::Native(build_allopen),
            option_keys: Some(&["annotation", "preset"]),
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: NOARG_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.noarg.NoArgComponentRegistrar",
            kind: ExtensionKind::Native(build_noarg),
            option_keys: Some(&["annotation", "preset", "invokeInitializers"]),
            unimplemented_options: &[("invokeInitializers", OptionSetting::Exactly("true"))],
        });
        r.register(RegisteredExtension {
            plugin_id: SAM_WITH_RECEIVER_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.samWithReceiver.SamWithReceiverComponentRegistrar",
            kind: ExtensionKind::Native(build_sam_with_receiver),
            option_keys: Some(&["annotation"]),
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: ASSIGNMENT_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.assignment.plugin.AssignmentComponentRegistrar",
            kind: ExtensionKind::PartialNative(build_assignment),
            option_keys: Some(&["annotation"]),
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: COMPOSE_PLUGIN_ID,
            registrar: "androidx.compose.compiler.plugins.kotlin.ComposePluginRegistrar",
            kind: ExtensionKind::PartialNative(build_compose),
            option_keys: Some(ComposeOptions::KEYS),
            unimplemented_options: ComposeOptions::UNIMPLEMENTED,
        });
        r.register(RegisteredExtension {
            plugin_id: ATOMICFU_PLUGIN_ID,
            registrar:
                "org.jetbrains.kotlinx.atomicfu.compiler.extensions.AtomicfuComponentRegistrar",
            kind: ExtensionKind::PartialNative(build_atomicfu),
            option_keys: Some(&[]),
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: PARCELIZE_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.parcelize.ParcelizeComponentRegistrar",
            kind: ExtensionKind::PartialNative(build_parcelize),
            option_keys: Some(&["additionalAnnotation", "experimentalCodeGeneration"]),
            unimplemented_options: &[(
                "experimentalCodeGeneration",
                OptionSetting::Exactly("true"),
            )],
        });
        r.register(RegisteredExtension {
            plugin_id: POWER_ASSERT_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.powerassert.PowerAssertCompilerPluginRegistrar",
            kind: ExtensionKind::PartialNativeWithoutHost(build_powerassert),
            option_keys: Some(&["function"]),
            unimplemented_options: &[],
        });
        r.register(RegisteredExtension {
            plugin_id: KSP_PLUGIN_ID,
            registrar: "com.google.devtools.ksp.KotlinSymbolProcessingComponentRegistrar",
            kind: ExtensionKind::CodegenHost,
            option_keys: None,
            unimplemented_options: &[],
        });
        // kotlinc's scripting plugin jar declares a K2 and a legacy registrar.
        for registrar in [
            "org.jetbrains.kotlin.scripting.compiler.plugin.ScriptingK2CompilerPluginRegistrar",
            "org.jetbrains.kotlin.scripting.compiler.plugin.ScriptingCompilerConfigurationComponentRegistrar",
        ] {
            r.register(RegisteredExtension {
                plugin_id: SCRIPTING_PLUGIN_ID,
                registrar,
                kind: ExtensionKind::ScriptsOnly,
                option_keys: None,
                unimplemented_options: &[],
            });
        }
        r.register(RegisteredExtension {
            plugin_id: KAPT_PLUGIN_ID,
            registrar: "org.jetbrains.kotlin.kapt.KaptCompilerPluginRegistrar",
            kind: ExtensionKind::ConfiguredOnly,
            option_keys: None,
            unimplemented_options: &[],
        });
        r
    }

    pub fn register(&mut self, ext: RegisteredExtension) {
        self.extensions.push(ext);
    }

    /// Every registered extension, in registration order.
    pub fn extensions(&self) -> &[RegisteredExtension] {
        &self.extensions
    }

    pub fn is_registered(&self, plugin_id: &str) -> bool {
        self.extensions.iter().any(|e| e.plugin_id == plugin_id)
    }

    /// Every registered native extension, for an analysis that has no plugin switches to read: an
    /// editor over a project model that does not report compiler-plugin classpaths, where resolving
    /// `Foo.serializer()` matters more than kotlinc's exact no-plugin behaviour.
    pub fn every_native_extension(&self) -> NativePlugins {
        NativePlugins {
            enabled: self
                .extensions
                .iter()
                .filter_map(|ext| match ext.kind {
                    ExtensionKind::Native(build) => Some(EnabledNative {
                        plugin_id: ext.plugin_id,
                        build,
                        options: Vec::new(),
                    }),
                    ExtensionKind::PartialNative(_)
                    | ExtensionKind::PartialNativeWithoutHost(_)
                    | ExtensionKind::CodegenHost
                    | ExtensionKind::ScriptsOnly
                    | ExtensionKind::ConfiguredOnly => None,
                })
                .collect(),
            ..NativePlugins::none()
        }
    }

    /// Join registration with the per-compilation switches: select the active native plugins, flag
    /// KSP, and emit diagnostics (including a hard error for any plugin jar krusty can't honor).
    ///
    /// Each requested jar is identified by the registrars it declares, as kotlinc's `ServiceLoader`
    /// identifies it; an extension is active when a requested jar declares its registrar or `-P`
    /// options name its plugin id.
    pub fn resolve(&self, act: &Activation) -> Resolved {
        let mut native = NativePlugins {
            enabled: Vec::new(),
            config: act.config.clone(),
            classpath: act.classpath.to_vec(),
            compilation_target: None,
            status_plugin: None,
            hosted_queries: None,
        };
        let order_constraints = match plugin_order::parse_constraints(&act.config.order_constraints)
        {
            Ok(constraints) => constraints,
            Err(message) => {
                return Resolved {
                    native,
                    ksp_active: false,
                    hosted_jars: Vec::new(),
                    hosted_options: Vec::new(),
                    diagnostics: vec![PluginDiagnostic::UnparsedOrderConstraint { message }],
                };
            }
        };
        let mut ksp_active = false;
        let mut diagnostics = Vec::new();
        let jar_registrars = act
            .config
            .all_plugin_jars()
            .map(|jar| (jar, declared_registrars_by_kind(jar)))
            .collect::<Vec<_>>();
        let jars = jar_registrars
            .iter()
            .map(|(jar, by_kind)| {
                let flat = by_kind
                    .as_ref()
                    .map(|(k2, legacy)| k2.iter().chain(legacy).cloned().collect());
                (*jar, flat)
            })
            .collect::<Vec<_>>();
        // kotlinc orders the loaded plugins, and rejects a cycle among them, before it processes any
        // plugin's options, so a cycle is the compilation's only error.
        let registration_order =
            match self.registration_order(act.config, &order_constraints, &jars) {
                Ok(order) => order,
                Err(cycle) => {
                    return Resolved {
                        native,
                        ksp_active,
                        hosted_jars: Vec::new(),
                        hosted_options: Vec::new(),
                        diagnostics: vec![PluginDiagnostic::OrderCycle(cycle)],
                    };
                }
            };

        // The extensions that answer this compilation; a host answers for the others.
        let answering = self
            .extensions
            .iter()
            .filter(|ext| act.module_ir_host.leaves_to_krusty(&ext.kind))
            .collect::<Vec<_>>();
        for ext in answering.iter().copied() {
            let jar = jars
                .iter()
                .find(|(_, registrars)| {
                    registrars
                        .iter()
                        .flatten()
                        .any(|registrar| registrar == ext.registrar)
                })
                .map(|(jar, _)| jar.to_string());
            if jar.is_none() && !act.config.configures(ext.plugin_id) {
                continue;
            }
            let options = act.config.options_for(ext.plugin_id, jar.as_deref());
            if let Some(keys) = ext.option_keys {
                diagnostics.extend(
                    options
                        .iter()
                        .filter(|option| !keys.contains(&option.key.as_str()))
                        .map(|option| PluginDiagnostic::UnsupportedOption {
                            option: option.clone(),
                        }),
                );
            }
            diagnostics.extend(
                options
                    .iter()
                    .filter(|option| {
                        ext.unimplemented_options.iter().any(|(key, setting)| {
                            option.key == *key && setting.matches(&option.value)
                        })
                    })
                    .map(|option| PluginDiagnostic::UnimplementedOption {
                        option: option.clone(),
                    }),
            );
            if let (
                ExtensionKind::Native(_)
                | ExtensionKind::PartialNative(_)
                | ExtensionKind::PartialNativeWithoutHost(_),
                Some(jar),
            ) = (&ext.kind, jar.as_deref())
            {
                if let Some(release) = declared_release(jar)
                    .filter(|release| !reproduces_plugin_release(release, act.reproduced_releases))
                {
                    diagnostics.push(PluginDiagnostic::UnsupportedRelease {
                        plugin_id: ext.plugin_id.to_string(),
                        jar: jar.to_string(),
                        release,
                        reproduced: act
                            .reproduced_releases
                            .iter()
                            .map(ToString::to_string)
                            .collect(),
                    });
                    continue;
                }
            }
            match ext.kind {
                ExtensionKind::Native(build) => {
                    native.enabled.push(EnabledNative {
                        plugin_id: ext.plugin_id,
                        build,
                        options,
                    });
                    diagnostics.push(PluginDiagnostic::NativeSubstitution {
                        plugin_id: ext.plugin_id.to_string(),
                        jar,
                    });
                }
                ExtensionKind::PartialNative(build)
                | ExtensionKind::PartialNativeWithoutHost(build) => {
                    native.enabled.push(EnabledNative {
                        plugin_id: ext.plugin_id,
                        build,
                        options,
                    });
                    diagnostics.push(PluginDiagnostic::PartialSubstitution {
                        plugin_id: ext.plugin_id.to_string(),
                    });
                }
                ExtensionKind::CodegenHost if act.codegen_host => {
                    ksp_active = true;
                    diagnostics.push(PluginDiagnostic::Hosted {
                        plugin_id: ext.plugin_id.to_string(),
                    });
                }
                ExtensionKind::CodegenHost => {
                    diagnostics.push(PluginDiagnostic::HostUnavailable {
                        plugin_id: ext.plugin_id.to_string(),
                    });
                }
                ExtensionKind::ScriptsOnly => {}
                ExtensionKind::ConfiguredOnly if options.is_empty() => {}
                ExtensionKind::ConfiguredOnly => diagnostics.push(PluginDiagnostic::Unsupported {
                    plugin: jar.unwrap_or_else(|| format!("plugin id '{}'", ext.plugin_id)),
                }),
            }
        }

        // A jar that declares a registrar no registered extension answers to is a FIR/IR plugin krusty
        // can neither run nor substitute, and one that cannot be read is a plugin krusty cannot even
        // identify — fail rather than silently mis-compile.
        let mut hosted_jars = Vec::new();
        for (jar, by_kind) in &jar_registrars {
            let filter_unknown = |registrars: &[String]| -> Vec<String> {
                registrars
                    .iter()
                    .filter(|registrar| {
                        !answering
                            .iter()
                            .any(|ext| ext.registrar == registrar.as_str())
                    })
                    .cloned()
                    .collect()
            };
            let unknown_k2 = by_kind.as_ref().map(|(k2, _)| filter_unknown(k2));
            let unknown_legacy = by_kind.as_ref().map(|(_, legacy)| filter_unknown(legacy));
            if unknown_k2
                .as_ref()
                .zip(unknown_legacy.as_ref())
                .is_some_and(|(k2, legacy)| k2.is_empty() && legacy.is_empty())
            {
                continue;
            }
            // A jar the driver's K2 module-IR host can run must be readable, declare at least one
            // unknown K2 `CompilerPluginRegistrar`, and carry no keyless `-Xcompiler-plugin`
            // options that the legacy `-P` host interface cannot address. Legacy K1-only
            // `ComponentRegistrar` jars stay unsupported rather than being forwarded to the K2 host.
            let has_modern_options = act.config.compiler_plugins.iter().any(|spec| {
                !spec.options.is_empty() && spec.classpath.iter().any(|entry| entry == jar)
            });
            let hosted = act.module_ir_host != ModuleIrHost::Absent && !has_modern_options;
            if let Some(registrars) = unknown_k2.filter(|k2| hosted && !k2.is_empty()) {
                hosted_jars.push(HostedJar {
                    jar: jar.to_string(),
                    registrars,
                });
                diagnostics.push(PluginDiagnostic::HostedModuleIr {
                    jar: jar.to_string(),
                });
            } else {
                diagnostics.push(PluginDiagnostic::Unsupported {
                    plugin: jar.to_string(),
                });
            }
        }

        // ...and a plugin activated purely via `-P plugin:<id>:…` (no jar) for an UNregistered id is
        // equally unsupported — except when a module-IR host will validate options against the
        // hosted jars it loads.
        let mut hosted_options = Vec::new();
        if act.module_ir_host == ModuleIrHost::Absent || hosted_jars.is_empty() {
            let mut flagged_ids: Vec<&str> = Vec::new();
            for opt in &act.config.options {
                let known = answering.iter().any(|e| e.plugin_id == opt.id);
                if !known && !flagged_ids.contains(&opt.id.as_str()) {
                    flagged_ids.push(&opt.id);
                    diagnostics.push(PluginDiagnostic::Unsupported {
                        plugin: format!("plugin id '{}'", opt.id),
                    });
                }
            }
        } else {
            hosted_options = act
                .config
                .options
                .iter()
                .filter(|opt| !answering.iter().any(|e| e.plugin_id == opt.id))
                .map(|opt| format!("plugin:{}:{}={}", opt.id, opt.key, opt.value))
                .collect();
        }

        native.enabled.sort_by_key(|enabled| {
            registration_order
                .iter()
                .position(|plugin_id| *plugin_id == enabled.plugin_id)
                .unwrap_or(usize::MAX)
        });

        Resolved {
            native,
            ksp_active,
            hosted_jars,
            hosted_options,
            diagnostics,
        }
    }

    /// The ids of the registered extensions the requested jars load, in the order kotlinc registers
    /// them: the `-Xplugin` classpath's registrars, then the `-Xcompiler-plugin` registrations', each
    /// set in its load order rearranged by the `-Xcompiler-plugin-order` constraints
    /// ([`plugin_order::registration_order`]). A registrar no extension answers to keeps its place
    /// with no id; it is refused on its own. An extension activated only by `-P` options has no
    /// registrar loaded, so it has no place here.
    fn registration_order(
        &self,
        config: &PluginConfig,
        constraints: &[PluginOrderConstraint],
        jars: &[(&str, Option<Vec<String>>)],
    ) -> Result<Vec<&'static str>, PluginOrderCycle> {
        let (legacy, modern) = jars.split_at(config.plugin_jars.len().min(jars.len()));
        let mut order = Vec::new();
        for set in [legacy, modern] {
            let plugins = set
                .iter()
                .flat_map(|(_, registrars)| registrars.iter().flatten())
                .map(|registrar| {
                    self.extensions
                        .iter()
                        .find(|extension| extension.registrar == registrar)
                        .map(|extension| extension.plugin_id)
                })
                .collect::<Vec<_>>();
            order.extend(
                plugin_order::registration_order(&plugins, constraints)?
                    .into_iter()
                    .filter_map(|index| plugins[index]),
            );
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(args: &[&str]) -> PluginConfig {
        PluginConfig::parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    /// A registered extension's registrar, read from the registry so no test spells a plugin's classes.
    fn registrar_of(plugin_id: &str) -> &'static str {
        PluginRegistry::with_builtins()
            .extensions()
            .iter()
            .find(|ext| ext.plugin_id == plugin_id)
            .map(|ext| ext.registrar)
            .expect("a builtin extension")
    }

    const LEGACY_SERVICE: &str = LEGACY_REGISTRAR_SERVICE;

    /// A fresh directory for one test's plugin jars.
    fn scratch() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "krusty-plugin-registry-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test directory");
        dir
    }

    /// A jar named `file_name` whose `service` file declares `registrars` (after a license comment, as
    /// real plugin jars carry one). Returns its path.
    fn jar_declaring(file_name: &str, service: &str, registrars: &[&str]) -> String {
        released_jar_declaring(file_name, service, registrars, None)
    }

    /// The same, whose manifest declares `release` as its `Implementation-Version` when given.
    fn released_jar_declaring(
        file_name: &str,
        service: &str,
        registrars: &[&str],
        release: Option<&str>,
    ) -> String {
        use std::io::Write;
        let path = scratch().join(file_name);
        let mut archive =
            zip::ZipWriter::new(std::fs::File::create(&path).expect("create the test jar"));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        archive
            .start_file("META-INF/MANIFEST.MF", options)
            .expect("start the manifest");
        archive
            .write_all(b"Manifest-Version: 1.0\n")
            .expect("write the manifest");
        if let Some(release) = release {
            archive
                .write_all(format!("Implementation-Version: {release}\n").as_bytes())
                .expect("write the manifest's release");
        }
        if !registrars.is_empty() {
            archive
                .start_file(service, options)
                .expect("start the service file");
            let text = format!("# Licensed to nobody.\n\n{}\n", registrars.join("\n"));
            archive
                .write_all(text.as_bytes())
                .expect("write the service file");
        }
        archive.finish().expect("finish the test jar");
        path.display().to_string()
    }

    /// A plugin jar declaring `registrars` the current way.
    fn plugin_jar(file_name: &str, registrars: &[&str]) -> String {
        jar_declaring(file_name, K2_REGISTRAR_SERVICE, registrars)
    }

    /// A plugin no registry entry answers to: a neutral stand-in for any third-party FIR/IR plugin.
    const WIDGET_REGISTRAR: &str = "org.example.widget.WidgetComponentRegistrar";

    fn activation<'a>(config: &'a PluginConfig, classpath: &'a [String]) -> Activation<'a> {
        Activation {
            config,
            classpath,
            module_name: "app",
            codegen_host: true,
            module_ir_host: ModuleIrHost::Absent,
            reproduced_releases: &["2.4.21"],
        }
    }

    #[test]
    fn builtins_register_serialization_allopen_noarg_sam_with_receiver_compose_and_ksp() {
        let r = PluginRegistry::with_builtins();
        assert!(r.is_registered(SERIALIZATION_PLUGIN_ID));
        assert!(r.is_registered(ALLOPEN_PLUGIN_ID));
        assert!(r.is_registered(NOARG_PLUGIN_ID));
        assert!(r.is_registered(SAM_WITH_RECEIVER_PLUGIN_ID));
        assert!(r.is_registered(COMPOSE_PLUGIN_ID));
        assert!(r.is_registered(ATOMICFU_PLUGIN_ID));
        assert!(r.is_registered(PARCELIZE_PLUGIN_ID));
        assert!(r.is_registered(KSP_PLUGIN_ID));
    }

    #[test]
    fn atomicfu_runs_natively_and_notes_that_its_coverage_is_partial() {
        let jar = plugin_jar(
            "kotlin-atomicfu-compiler-plugin-embeddable.jar",
            &[registrar_of(ATOMICFU_PLUGIN_ID)],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.host("app").plugin_names(), vec!["atomicfu"]);
        assert!(!resolved.has_errors());
        assert_eq!(resolved.diagnostics.len(), 1);
        assert!(matches!(
            &resolved.diagnostics[0],
            PluginDiagnostic::PartialSubstitution { plugin_id } if plugin_id == ATOMICFU_PLUGIN_ID
        ));
    }

    #[test]
    fn compose_runs_natively_and_notes_that_its_coverage_is_partial() {
        let jar = plugin_jar(
            "compose-compiler-plugin.jar",
            &["androidx.compose.compiler.plugins.kotlin.ComposePluginRegistrar"],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:sourceInformation=true",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.host("app").plugin_names(), vec!["compose"]);
        assert!(!resolved.has_errors());
        assert_eq!(resolved.diagnostics.len(), 1);
        assert!(matches!(
            &resolved.diagnostics[0],
            PluginDiagnostic::PartialSubstitution { plugin_id } if plugin_id == COMPOSE_PLUGIN_ID
        ));
    }

    #[test]
    fn compose_live_literals_are_refused_as_unimplemented() {
        let c = cfg(&[
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:liveLiterals=true",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.has_errors());
        assert!(resolved.diagnostics.iter().any(|diagnostic| matches!(
            diagnostic,
            PluginDiagnostic::UnimplementedOption { option } if option.key == "liveLiterals"
        )));
    }

    /// krusty writes no Compose metrics or reports, so a request for either fails the compile; an
    /// empty destination asks for nothing and is accepted.
    #[test]
    fn compose_reports_are_refused_until_krusty_writes_them() {
        let option = |key: &str, value: &str| PluginOption {
            id: COMPOSE_PLUGIN_ID.to_string(),
            key: key.to_string(),
            value: value.to_string(),
        };
        let c = cfg(&[
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:metricsDestination=build/metrics",
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:reportsDestination=build/reports",
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:reportsDestination=",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.diagnostics,
            vec![
                PluginDiagnostic::UnimplementedOption {
                    option: option("metricsDestination", "build/metrics"),
                },
                PluginDiagnostic::UnimplementedOption {
                    option: option("reportsDestination", "build/reports"),
                },
                PluginDiagnostic::PartialSubstitution {
                    plugin_id: COMPOSE_PLUGIN_ID.to_string(),
                },
            ]
        );
    }

    /// A named runtime version replaces the runtime features the pass detects on the classpath
    /// (such as parameter names in source information), so the pass refuses it; none is the
    /// default.
    #[test]
    fn a_compose_target_runtime_version_is_refused() {
        let c = cfg(&[
            "-P",
            "plugin:androidx.compose.compiler.plugins.kotlin:targetRuntimeVersion=1.8",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.diagnostics,
            vec![
                PluginDiagnostic::UnimplementedOption {
                    option: PluginOption {
                        id: COMPOSE_PLUGIN_ID.to_string(),
                        key: "targetRuntimeVersion".to_string(),
                        value: "1.8".to_string(),
                    },
                },
                PluginDiagnostic::PartialSubstitution {
                    plugin_id: COMPOSE_PLUGIN_ID.to_string(),
                },
            ]
        );
    }

    #[test]
    fn a_plugin_jar_of_a_supported_release_is_substituted() {
        let jar = released_jar_declaring(
            "allopen-compiler-plugin-2.4.21.jar",
            K2_REGISTRAR_SERVICE,
            &[registrar_of(ALLOPEN_PLUGIN_ID)],
            Some("2.4.21-release-377"),
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.plugin_ids(), vec![ALLOPEN_PLUGIN_ID]);
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: ALLOPEN_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }]
        );
    }

    #[test]
    fn a_plugin_jar_of_an_unsupported_release_is_rejected() {
        for release in ["2.4.10-release-377", "2.4.21-dev-123", "2.3.0"] {
            let jar = released_jar_declaring(
                "kotlin-serialization-compiler-plugin.jar",
                K2_REGISTRAR_SERVICE,
                &[registrar_of(SERIALIZATION_PLUGIN_ID)],
                Some(release),
            );
            let c = cfg(&[&format!("-Xplugin={jar}")]);
            let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
            assert!(resolved.native.is_empty(), "{release}");
            let diagnostic = PluginDiagnostic::UnsupportedRelease {
                plugin_id: SERIALIZATION_PLUGIN_ID.to_string(),
                jar: jar.clone(),
                release: release.to_string(),
                reproduced: vec!["2.4.21".to_string()],
            };
            assert!(diagnostic.is_error());
            assert_eq!(
                diagnostic.message(),
                format!(
                    "krusty: the '{SERIALIZATION_PLUGIN_ID}' compiler-plugin jar '{jar}' is from \
                     Kotlin {release}, which krusty does not reproduce (supported: 2.4.21). Use \
                     the plugin jar of a supported Kotlin release, or compile this module with \
                     kotlinc."
                )
            );
            assert_eq!(resolved.diagnostics, vec![diagnostic], "{release}");
        }
    }

    #[test]
    fn allopen_resolves_to_native_and_reads_its_options() {
        let jar = plugin_jar(
            "allopen-compiler-plugin.jar",
            &[registrar_of(ALLOPEN_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.allopen:annotation=test.AllOpen",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.plugin_ids(), vec![ALLOPEN_PLUGIN_ID]);
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: ALLOPEN_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }]
        );
        assert!(resolved
            .native
            .host("app")
            .open_by_default_annotations()
            .contains(&crate::types::type_name("test/AllOpen")));
    }

    /// kotlinc 2.4.20 refuses a key the all-open command-line processor does not declare, in these
    /// words, and compiles nothing.
    #[test]
    fn an_option_key_the_plugin_does_not_declare_is_kotlincs_error() {
        let jar = plugin_jar(
            "allopen-compiler-plugin.jar",
            &[registrar_of(ALLOPEN_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.allopen:annotations=AllOpen",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        let errors = resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .map(PluginDiagnostic::message)
            .collect::<Vec<_>>();
        assert_eq!(
            errors,
            vec!["unsupported plugin option: org.jetbrains.kotlin.allopen:annotations=AllOpen"]
        );
    }

    /// kotlinc's modern syntax configures the plugin its jars load:
    /// `-Xcompiler-plugin=<jar>=annotation=…,preset=…`.
    #[test]
    fn modern_syntax_options_configure_the_plugin_their_jar_loads() {
        let jar = plugin_jar(
            "allopen-compiler-plugin.jar",
            &[registrar_of(ALLOPEN_PLUGIN_ID)],
        );
        let c = cfg(&[&format!(
            "-Xcompiler-plugin={jar}=annotation=test.AllOpen,preset=spring"
        )]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: ALLOPEN_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }]
        );
        let host = resolved.native.host("app");
        let annotations = host.open_by_default_annotations();
        assert!(annotations.contains(&crate::types::type_name("test/AllOpen")));
        assert!(annotations.contains(&crate::types::type_name(
            "org/springframework/stereotype/Component"
        )));
    }

    /// kotlinc 2.4.20 refuses an undeclared key given in the modern syntax too, naming no plugin.
    #[test]
    fn an_undeclared_modern_syntax_key_is_kotlincs_error() {
        let jar = plugin_jar(
            "allopen-compiler-plugin.jar",
            &[registrar_of(ALLOPEN_PLUGIN_ID)],
        );
        let c = cfg(&[&format!("-Xcompiler-plugin={jar}=bogus=1")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        let errors = resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .map(PluginDiagnostic::message)
            .collect::<Vec<_>>();
        assert_eq!(errors, vec!["unsupported plugin option: <NO_ID>:bogus=1"]);
    }

    #[test]
    fn noarg_resolves_to_native_and_reads_its_options() {
        let jar = plugin_jar(
            "noarg-compiler-plugin.jar",
            &[registrar_of(NOARG_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.noarg:annotation=test.NoArg",
            "-P",
            "plugin:org.jetbrains.kotlin.noarg:invokeInitializers=false",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.plugin_ids(), vec![NOARG_PLUGIN_ID]);
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: NOARG_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }]
        );
        assert!(resolved
            .native
            .host("app")
            .no_arg_constructor_annotations()
            .contains(&crate::types::type_name("test/NoArg")));
    }

    #[test]
    fn sam_with_receiver_resolves_to_native_and_rejects_its_unregistered_preset_option() {
        let jar = plugin_jar(
            "sam-with-receiver-compiler-plugin.jar",
            &[registrar_of(SAM_WITH_RECEIVER_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.samWithReceiver:annotation=test.WithReceiver",
            "-P",
            "plugin:org.jetbrains.kotlin.samWithReceiver:preset=gradle-kotlin-dsl",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.native.plugin_ids(),
            vec![SAM_WITH_RECEIVER_PLUGIN_ID]
        );
        assert_eq!(
            resolved.diagnostics,
            vec![
                PluginDiagnostic::UnsupportedOption {
                    option: PluginOption {
                        id: SAM_WITH_RECEIVER_PLUGIN_ID.to_string(),
                        key: "preset".to_string(),
                        value: "gradle-kotlin-dsl".to_string(),
                    },
                },
                PluginDiagnostic::NativeSubstitution {
                    plugin_id: SAM_WITH_RECEIVER_PLUGIN_ID.to_string(),
                    jar: Some(jar),
                },
            ]
        );
        assert!(resolved.has_errors());
        assert!(resolved
            .native
            .host("app")
            .sam_with_receiver_annotations()
            .contains(&crate::types::type_name("test/WithReceiver")));
    }

    /// `invokeInitializers=true` is a declared no-arg option whose behaviour krusty does not
    /// implement, so the compile fails rather than emitting a constructor that skips initializers.
    #[test]
    fn an_unimplemented_option_setting_fails_the_compile() {
        let jar = plugin_jar(
            "noarg-compiler-plugin.jar",
            &[registrar_of(NOARG_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.noarg:invokeInitializers=true",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        let errors = resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .map(PluginDiagnostic::message)
            .collect::<Vec<_>>();
        assert_eq!(
            errors,
            vec![
                "krusty: plugin option org.jetbrains.kotlin.noarg:invokeInitializers=true is not \
                 implemented by krusty's built-in implementation; remove it or compile this module \
                 with kotlinc."
            ]
        );
    }

    #[test]
    fn serialization_resolves_to_native_with_substitution_info() {
        let jar = plugin_jar(
            "kotlinx-serialization-compiler-plugin.jar",
            &[registrar_of(SERIALIZATION_PLUGIN_ID)],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let cp = vec!["/k/kotlinx-serialization-core-jvm-1.8.1.jar".to_string()];
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &cp));

        assert_eq!(resolved.native.plugin_ids(), vec![SERIALIZATION_PLUGIN_ID]);
        assert_eq!(
            resolved.native.host("app").plugin_names(),
            vec!["kotlinx.serialization"]
        );
        assert!(!resolved.ksp_active);
        assert!(!resolved.has_errors());
        // INFO: krusty substituted its own implementation, not the supplied jar.
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::NativeSubstitution {
                plugin_id: SERIALIZATION_PLUGIN_ID.to_string(),
                jar: Some(jar),
            }]
        );
    }

    #[test]
    fn ksp_resolves_to_host() {
        // KSP1 declares its registrar in the legacy `ComponentRegistrar` service file.
        let jar = jar_declaring(
            "symbol-processing-cmdline.jar",
            LEGACY_SERVICE,
            &[registrar_of(KSP_PLUGIN_ID)],
        );
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:com.google.devtools.ksp.symbol-processing:apclasspath=/p/proc.jar",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.ksp_active);
        assert!(resolved.native.is_empty());
        assert!(!resolved.has_errors());
        assert!(matches!(
            resolved.diagnostics.as_slice(),
            [PluginDiagnostic::Hosted { plugin_id }] if plugin_id == KSP_PLUGIN_ID
        ));
    }

    #[test]
    fn unsupported_plugin_is_a_hard_error() {
        // A FIR/IR plugin krusty neither reimplements nor can host → must error, not ignore.
        let jar = plugin_jar("widget-compiler-plugin.jar", &[WIDGET_REGISTRAR]);
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported {
                plugin: jar.clone()
            }]
        );
        assert!(resolved.has_errors());
        let msg = resolved.diagnostics[0].message();
        assert!(msg.contains(&jar));
        assert!(msg.contains("unsupported"));
    }

    #[test]
    fn a_driver_hosting_every_plugin_receives_the_jars_krusty_would_substitute() {
        for plugin_id in [ALLOPEN_PLUGIN_ID, COMPOSE_PLUGIN_ID, POWER_ASSERT_PLUGIN_ID] {
            let registrar = registrar_of(plugin_id);
            let jar = jar_declaring("plugin.jar", K2_REGISTRAR_SERVICE, &[registrar]);
            let option = format!("plugin:{plugin_id}:key=value");
            let config = cfg(&[&format!("-Xplugin={jar}"), "-P", &option]);
            let resolved = PluginRegistry::with_builtins().resolve(&Activation {
                config: &config,
                classpath: &[],
                module_name: "main",
                codegen_host: false,
                module_ir_host: ModuleIrHost::EveryPlugin,
                reproduced_releases: &[],
            });
            assert_eq!(resolved.native.plugin_ids(), Vec::<&str>::new());
            assert_eq!(
                resolved.hosted_jars,
                [HostedJar {
                    jar: jar.clone(),
                    registrars: vec![registrar.to_string()],
                }]
            );
            assert_eq!(resolved.hosted_options, [option]);
            assert_eq!(
                resolved.diagnostics,
                [PluginDiagnostic::HostedModuleIr { jar }]
            );
        }
    }

    /// A driver that runs a module-IR host hands it the jar of a plugin krusty neither reimplements
    /// nor substitutes, instead of refusing the compilation. Which jars those are is the registry's
    /// answer, from the registrars the jars declare; krusty starts nothing itself.
    #[test]
    fn a_driver_with_a_module_ir_host_receives_the_jar_of_a_plugin_krusty_does_not_implement() {
        let jar = plugin_jar("widget-compiler-plugin.jar", &[WIDGET_REGISTRAR]);
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let act = Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.hosted_jars,
            vec![HostedJar {
                jar: jar.clone(),
                registrars: vec![WIDGET_REGISTRAR.to_string()],
            }]
        );
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::HostedModuleIr { jar }]
        );
        assert!(!resolved.has_errors());
    }

    /// One jar may declare a plugin krusty substitutes beside one it does not implement: the first is
    /// substituted, and the jar goes to the host for the second only. The hosted entry names just the
    /// unknown registrar, because the host loads every registrar a jar declares unless told which, and
    /// the substituted plugin would otherwise run twice.
    #[test]
    fn a_jar_declaring_a_substituted_and_an_unknown_registrar_is_both_substituted_and_hosted() {
        let jar = plugin_jar(
            "bundle.jar",
            &[registrar_of(SERIALIZATION_PLUGIN_ID), WIDGET_REGISTRAR],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let act = Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert_eq!(resolved.native.plugin_ids(), vec![SERIALIZATION_PLUGIN_ID]);
        assert_eq!(
            resolved.hosted_jars,
            vec![HostedJar {
                jar,
                registrars: vec![WIDGET_REGISTRAR.to_string()],
            }]
        );
        assert!(!resolved.has_errors());
    }

    /// A jar krusty cannot even read cannot be handed to a host: it stays an error.
    #[test]
    fn an_unreadable_jar_is_an_error_even_where_a_module_ir_host_runs() {
        let junk = scratch().join("junk-hosted.jar");
        std::fs::write(&junk, b"not a zip archive").expect("write the junk jar");
        let junk = junk.to_string_lossy().into_owned();
        let c = cfg(&[&format!("-Xplugin={junk}")]);
        let act = Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert!(resolved.hosted_jars.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported { plugin: junk }]
        );
    }

    #[test]
    fn a_driver_with_a_module_ir_host_allows_plugin_options_when_hosted_jars_are_present() {
        let jar = plugin_jar("power-assert.jar", &[WIDGET_REGISTRAR]);
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require",
        ]);
        let act = Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert_eq!(
            resolved.hosted_jars,
            vec![HostedJar {
                jar: jar.clone(),
                registrars: vec![WIDGET_REGISTRAR.to_string()],
            }]
        );
        assert_eq!(
            resolved.hosted_options,
            vec!["plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require".to_string()]
        );
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::HostedModuleIr { jar }]
        );
        assert!(!resolved.has_errors());
    }

    #[test]
    fn mixed_native_and_hosted_options_forward_only_unregistered_plugin_options_and_refuse_modern_options(
    ) {
        let ser_jar = plugin_jar("ser.jar", &[registrar_of(SERIALIZATION_PLUGIN_ID)]);
        let host_jar = plugin_jar("widget-host.jar", &[WIDGET_REGISTRAR]);
        let mixed = cfg(&[
            &format!("-Xplugin={ser_jar},{host_jar}"),
            "-P",
            &format!("plugin:{SERIALIZATION_PLUGIN_ID}:disableIntrinsic=true"),
            "-P",
            "plugin:org.jetbrains.kotlin.powerassert:functions=kotlin.require",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&mixed, &[])
        });
        assert_eq!(
            resolved.hosted_options,
            vec!["plugin:org.jetbrains.kotlin.powerassert:functions=kotlin.require".to_string()]
        );
        assert!(!resolved.has_errors());

        let modern = cfg(&[&format!("-Xcompiler-plugin={host_jar}=key=val")]);
        let modern_resolved = PluginRegistry::with_builtins().resolve(&Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&modern, &[])
        });
        assert!(modern_resolved.hosted_jars.is_empty());
        assert!(modern_resolved.hosted_options.is_empty());
        assert_eq!(
            modern_resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported { plugin: host_jar }]
        );
    }

    #[test]
    fn a_driver_with_a_module_ir_host_still_rejects_unknown_plugin_options_without_hosted_jars() {
        let c = cfg(&[
            "-P",
            "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require",
        ]);
        let act = Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert!(resolved.hosted_jars.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported {
                plugin: "plugin id 'org.jetbrains.kotlin.powerassert'".to_string(),
            }]
        );
        assert!(resolved.has_errors());
    }

    /// Power-Assert's rewrite covers less than its plugin, so the plugin's own jar runs wherever
    /// a host can run it, and the rewrite takes it only where none can.
    #[test]
    fn a_host_takes_the_power_assert_jar_and_the_rewrite_takes_it_without_one() {
        let registrar = registrar_of(POWER_ASSERT_PLUGIN_ID);
        let jar = plugin_jar("power-assert.jar", &[registrar]);
        let option = "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require";
        let c = cfg(&[&format!("-Xplugin={jar}"), "-P", option]);

        let hosted = PluginRegistry::with_builtins().resolve(&Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&c, &[])
        });
        assert_eq!(
            hosted.hosted_jars,
            vec![HostedJar {
                jar: jar.clone(),
                registrars: vec![registrar.to_string()],
            }]
        );
        assert_eq!(hosted.hosted_options, vec![option.to_string()]);
        assert_eq!(hosted.native.plugin_ids(), Vec::<&str>::new());

        let rewritten = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(rewritten.hosted_jars, Vec::new());
        assert_eq!(rewritten.hosted_options, Vec::<String>::new());
        assert_eq!(rewritten.native.plugin_ids(), vec![POWER_ASSERT_PLUGIN_ID]);
    }

    /// kotlinc finds a plugin through the registrar its jar declares, whatever the file is called; so
    /// does krusty. A jar named like the serialization plugin but declaring another registrar is that
    /// other plugin, and the serialization registrar in a jar of any name is serialization.
    #[test]
    fn a_jar_is_recognized_by_the_registrar_it_declares_not_its_name() {
        let impostor = plugin_jar(
            "kotlinx-serialization-compiler-plugin.jar",
            &[WIDGET_REGISTRAR],
        );
        let c = cfg(&[&format!("-Xplugin={impostor}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported { plugin: impostor }]
        );

        let renamed = plugin_jar("plugin-7.jar", &[registrar_of(SERIALIZATION_PLUGIN_ID)]);
        let c = cfg(&[&format!("-Xplugin={renamed}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.plugin_ids(), vec![SERIALIZATION_PLUGIN_ID]);
        assert!(!resolved.has_errors());
    }

    /// One jar may register several plugins; any one krusty cannot run fails the compile even when
    /// another is a plugin it substitutes.
    #[test]
    fn a_jar_declaring_any_unknown_registrar_is_an_error() {
        let jar = plugin_jar(
            "bundle.jar",
            &[registrar_of(SERIALIZATION_PLUGIN_ID), WIDGET_REGISTRAR],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.has_errors());
        assert!(resolved
            .diagnostics
            .contains(&PluginDiagnostic::Unsupported { plugin: jar }));
    }

    /// A requested entry krusty cannot read cannot be identified, so it cannot be honoured: an error,
    /// never a quiet "no plugin". (kotlinc fails on it too.)
    #[test]
    fn an_unreadable_plugin_entry_is_an_error() {
        let junk = scratch().join("junk.jar");
        std::fs::write(&junk, b"not a zip archive").expect("write the junk jar");
        let junk = junk.display().to_string();
        let missing = scratch().join("absent.jar").display().to_string();
        let c = cfg(&[&format!("-Xplugin={junk},{missing}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![
                PluginDiagnostic::Unsupported { plugin: junk },
                PluginDiagnostic::Unsupported { plugin: missing },
            ]
        );
    }

    /// A readable jar that declares no registrar holds no plugin — a plugin's dependency jar, say.
    /// kotlinc loads nothing from it and compiles as without it (exit 0, measured on 2.4.20), and so
    /// does krusty: it was read and identified as declaring nothing, not skipped.
    #[test]
    fn a_jar_declaring_no_plugin_loads_nothing() {
        let jar = plugin_jar("support-library.jar", &[]);
        assert_eq!(declared_registrars(&jar), Some(Vec::new()));
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert_eq!(resolved.diagnostics, Vec::new());
    }

    /// kotlinc's default scripting plugin, which the Kotlin Gradle plugin puts on every JVM
    /// compilation's `-Xplugin` classpath, acts on script sources only. Requesting it — by its jar,
    /// whose two registrars (K2 and legacy) both answer to it, or by `-P` options — runs nothing and
    /// reports nothing, exactly as a kotlinc compile of `.kt` sources is unaffected by it.
    #[test]
    fn kotlincs_default_scripting_plugin_runs_nothing() {
        let registrars = PluginRegistry::with_builtins()
            .extensions()
            .iter()
            .filter(|ext| ext.plugin_id == SCRIPTING_PLUGIN_ID)
            .map(|ext| ext.registrar)
            .collect::<Vec<_>>();
        assert_eq!(registrars.len(), 2, "{registrars:?}");
        let jar = plugin_jar("kotlin-scripting-compiler-embeddable.jar", &registrars);
        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:kotlin.scripting:disable-script-definitions-autoloading=true",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert!(!resolved.ksp_active);
        assert_eq!(resolved.diagnostics, Vec::new());
    }

    /// The Kotlin Gradle plugin passes kapt's jar to every compile of a kapt project, with options
    /// only on kapt's own stub task. Without options kapt's registrar adds nothing kotlinc runs, so
    /// the jar alone runs nothing and reports nothing; with them it would generate stubs or process
    /// annotations, which krusty does not, so that request is unsupported.
    #[test]
    fn kapts_plugin_runs_only_once_its_options_configure_it() {
        let jar = plugin_jar(
            "kotlin-annotation-processing-gradle.jar",
            &[registrar_of(KAPT_PLUGIN_ID)],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert!(!resolved.ksp_active);
        assert_eq!(resolved.diagnostics, Vec::new());

        let c = cfg(&[
            &format!("-Xplugin={jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.kapt3:aptMode=stubs",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported { plugin: jar }]
        );

        let c = cfg(&["-P", "plugin:org.jetbrains.kotlin.kapt3:aptMode=stubs"]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::Unsupported {
                plugin: "plugin id 'org.jetbrains.kotlin.kapt3'".to_string()
            }]
        );
    }

    #[test]
    fn declared_release_reads_the_manifest_implementation_version() {
        use std::io::Write;
        let path = scratch().join("released.jar");
        let mut archive =
            zip::ZipWriter::new(std::fs::File::create(&path).expect("create the test jar"));
        archive
            .start_file(
                "META-INF/MANIFEST.MF",
                zip::write::SimpleFileOptions::default(),
            )
            .expect("start the manifest");
        archive
            .write_all(b"Manifest-Version: 1.0\r\nImplementation-Version: 2.4.21-release-377\r\n")
            .expect("write the manifest");
        archive.finish().expect("finish the test jar");
        let path = path.to_string_lossy();
        assert_eq!(
            declared_release(&path).as_deref(),
            Some("2.4.21-release-377")
        );
        let unversioned = plugin_jar("unversioned.jar", &[]);
        assert_eq!(declared_release(&unversioned), None);
    }

    #[test]
    fn declared_registrars_reads_both_service_files_from_a_jar_or_a_directory() {
        let current = plugin_jar("a.jar", &["p.One", "p.Two"]);
        assert_eq!(
            declared_registrars(&current),
            Some(vec!["p.One".to_string(), "p.Two".to_string()])
        );
        let legacy = jar_declaring("b.jar", LEGACY_SERVICE, &["p.Legacy"]);
        assert_eq!(
            declared_registrars(&legacy),
            Some(vec!["p.Legacy".to_string()])
        );

        let dir = scratch();
        let service = dir.join(K2_REGISTRAR_SERVICE);
        std::fs::create_dir_all(service.parent().expect("a services directory"))
            .expect("create the services directory");
        std::fs::write(&service, "p.FromDir # trailing comment\n").expect("write the service file");
        assert_eq!(
            declared_registrars(&dir.display().to_string()),
            Some(vec!["p.FromDir".to_string()])
        );
        assert_eq!(declared_registrars("/definitely/not/there.jar"), None);
    }

    #[test]
    fn unsupported_plugin_via_p_only_also_errors() {
        // An unregistered plugin wired by id with NO -Xplugin jar must still fail — not slip through
        // silently.
        let c = cfg(&["-P", "plugin:org.example.widget:level=3"]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(
            resolved.has_errors(),
            "unknown -P plugin id must fail the compile"
        );
        assert!(matches!(
            resolved.diagnostics.as_slice(),
            [PluginDiagnostic::Unsupported { plugin }] if plugin == "plugin id 'org.example.widget'"
        ));
    }

    #[test]
    fn known_plugin_via_p_only_activates_without_jar() {
        // KSP configured by -P with no -Xplugin jar still activates (and is NOT flagged unsupported).
        let c = cfg(&[
            "-P",
            "plugin:com.google.devtools.ksp.symbol-processing:apclasspath=/p/proc.jar",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.ksp_active);
        assert!(!resolved.has_errors());
    }

    #[test]
    fn no_plugins_resolves_clean() {
        let c = cfg(&["-classpath", "/k/stdlib.jar", "Main.kt"]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert!(resolved.native.is_empty());
        assert!(!resolved.ksp_active);
        assert!(resolved.diagnostics.is_empty());
    }

    #[test]
    fn third_party_native_extension_can_be_registered() {
        // The registry is OPEN: registering a new native extension makes krusty honor its plugin —
        // proving registration is general, not hardcoded to the two builtins.
        fn build_noop(
            _: &Activation,
            _: &[PluginOption],
            _: Option<CompilationTarget>,
        ) -> Box<dyn IrPlugin> {
            struct NoOp;
            impl IrPlugin for NoOp {
                fn name(&self) -> &str {
                    "vendor.noop"
                }
            }
            Box::new(NoOp)
        }
        let mut r = PluginRegistry::with_builtins();
        r.register(RegisteredExtension {
            plugin_id: "com.vendor.noop",
            registrar: "com.vendor.noop.NoOpRegistrar",
            kind: ExtensionKind::Native(build_noop),
            option_keys: None,
            unimplemented_options: &[],
        });
        let jar = plugin_jar("vendor-plugin.jar", &["com.vendor.noop.NoOpRegistrar"]);
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let resolved = r.resolve(&activation(&c, &[]));
        assert_eq!(
            resolved.native.host("app").plugin_names(),
            vec!["vendor.noop"]
        );
        assert!(!resolved.has_errors());
    }

    /// A driver that starts no codegen host (the kotlinc-compatible command line) must not report KSP
    /// "hosted" and then drop the sources it would have generated.
    #[test]
    fn a_codegen_host_is_an_error_where_no_host_runs() {
        let jar = jar_declaring(
            "symbol-processing.jar",
            LEGACY_SERVICE,
            &[registrar_of(KSP_PLUGIN_ID)],
        );
        let c = cfg(&[&format!("-Xplugin={jar}")]);
        let act = Activation {
            codegen_host: false,
            ..activation(&c, &[])
        };
        let resolved = PluginRegistry::with_builtins().resolve(&act);
        assert!(!resolved.ksp_active);
        assert!(resolved.native.is_empty());
        assert_eq!(
            resolved.diagnostics,
            vec![PluginDiagnostic::HostUnavailable {
                plugin_id: KSP_PLUGIN_ID.to_string()
            }]
        );
        assert!(resolved.has_errors());
    }

    /// `-Xcompiler-plugin` jars get the same verdicts as `-Xplugin` ones.
    #[test]
    fn modern_syntax_jars_are_resolved_like_legacy_ones() {
        let serialization = plugin_jar(
            "kotlinx-serialization-compiler-plugin.jar",
            &[registrar_of(SERIALIZATION_PLUGIN_ID)],
        );
        let widget = plugin_jar("widget-compiler-plugin.jar", &[WIDGET_REGISTRAR]);
        let c = cfg(&[
            &format!("-Xcompiler-plugin={serialization}"),
            &format!("-Xcompiler-plugin={widget}=level=3"),
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        assert_eq!(resolved.native.plugin_ids(), vec![SERIALIZATION_PLUGIN_ID]);
        assert_eq!(
            resolved.diagnostics,
            vec![
                PluginDiagnostic::NativeSubstitution {
                    plugin_id: SERIALIZATION_PLUGIN_ID.to_string(),
                    jar: Some(serialization),
                },
                PluginDiagnostic::Unsupported { plugin: widget },
            ]
        );
    }

    #[test]
    fn no_native_extension_runs_unless_selected() {
        assert!(NativePlugins::default().is_empty());
        assert!(NativePlugins::none().host("app").is_empty());
        let every = PluginRegistry::with_builtins().every_native_extension();
        assert_eq!(
            every.plugin_ids(),
            vec![
                SERIALIZATION_PLUGIN_ID,
                ALLOPEN_PLUGIN_ID,
                NOARG_PLUGIN_ID,
                SAM_WITH_RECEIVER_PLUGIN_ID
            ]
        );
        assert_eq!(
            every.host("app").plugin_names(),
            vec![
                "kotlinx.serialization",
                "allopen",
                "noarg",
                "sam-with-receiver"
            ]
        );
    }

    #[test]
    fn diagnostic_is_error_only_for_plugins_krusty_cannot_run() {
        let native = PluginDiagnostic::NativeSubstitution {
            plugin_id: "x".into(),
            jar: None,
        };
        let hosted = PluginDiagnostic::Hosted {
            plugin_id: "x".into(),
        };
        let unsupported = PluginDiagnostic::Unsupported { plugin: "x".into() };
        let unhostable = PluginDiagnostic::HostUnavailable {
            plugin_id: "x".into(),
        };
        assert!(!native.is_error());
        assert!(!hosted.is_error());
        assert!(unsupported.is_error());
        assert!(unhostable.is_error());
    }

    #[test]
    fn native_substitution_message_mentions_jar_only_when_present() {
        let with_jar = PluginDiagnostic::NativeSubstitution {
            plugin_id: "org.jetbrains.kotlinx.serialization".into(),
            jar: Some("/k/serial.jar".into()),
        }
        .message();
        assert!(with_jar.contains("org.jetbrains.kotlinx.serialization"));
        assert!(with_jar.contains("/k/serial.jar"));
        assert!(with_jar.contains("not executed"));

        let no_jar = PluginDiagnostic::NativeSubstitution {
            plugin_id: "org.jetbrains.kotlinx.serialization".into(),
            jar: None,
        }
        .message();
        assert!(no_jar.contains("org.jetbrains.kotlinx.serialization"));
        // With no jar the interpolation is empty — no stray quoted path.
        assert!(!no_jar.contains(".jar"));
    }

    #[test]
    fn hosted_message_names_the_plugin() {
        let msg = PluginDiagnostic::Hosted {
            plugin_id: KSP_PLUGIN_ID.into(),
        }
        .message();
        assert!(msg.contains(KSP_PLUGIN_ID));
        assert!(msg.contains("sidecar"));
    }

    #[test]
    fn new_registry_is_empty_then_open_to_registration() {
        let mut r = PluginRegistry::new();
        assert!(!r.is_registered(SERIALIZATION_PLUGIN_ID));
        r.register(RegisteredExtension {
            plugin_id: "vendor.x",
            registrar: "vendor.x.Registrar",
            kind: ExtensionKind::CodegenHost,
            option_keys: None,
            unimplemented_options: &[],
        });
        assert!(r.is_registered("vendor.x"));
        assert!(!r.is_registered("vendor.y"));
    }

    #[test]
    fn duplicate_unsupported_p_ids_are_flagged_once() {
        // The same unknown plugin id appearing in multiple -P options is reported a single time.
        let c = cfg(&[
            "-P",
            "plugin:vendor.unknown:a=1",
            "-P",
            "plugin:vendor.unknown:b=2",
        ]);
        let resolved = PluginRegistry::with_builtins().resolve(&activation(&c, &[]));
        let unsupported = resolved
            .diagnostics
            .iter()
            .filter(|d| matches!(d, PluginDiagnostic::Unsupported { .. }))
            .count();
        assert_eq!(unsupported, 1);
    }

    #[test]
    fn legacy_only_and_dual_mode_unknown_jars_route_k2_only_under_module_ir_host() {
        use std::io::Write;
        let legacy_jar = jar_declaring("legacy-only.jar", LEGACY_SERVICE, &[WIDGET_REGISTRAR]);
        let legacy_cfg = cfg(&[
            &format!("-Xplugin={legacy_jar}"),
            "-P",
            "plugin:org.example.widget:mode=strict",
        ]);
        let legacy_resolved = PluginRegistry::with_builtins().resolve(&Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&legacy_cfg, &[])
        });
        assert!(legacy_resolved.hosted_jars.is_empty());
        assert!(legacy_resolved.hosted_options.is_empty());
        assert_eq!(
            legacy_resolved.diagnostics,
            vec![
                PluginDiagnostic::Unsupported { plugin: legacy_jar },
                PluginDiagnostic::Unsupported {
                    plugin: "plugin id 'org.example.widget'".to_string(),
                },
            ]
        );

        let dual_path = scratch().join("dual-mode.jar");
        let mut archive =
            zip::ZipWriter::new(std::fs::File::create(&dual_path).expect("create dual jar"));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        archive
            .start_file(K2_REGISTRAR_SERVICE, options)
            .expect("start K2 service");
        archive
            .write_all(b"org.example.dual.K2Registrar\n")
            .expect("write K2 service");
        archive
            .start_file(LEGACY_REGISTRAR_SERVICE, options)
            .expect("start legacy service");
        archive
            .write_all(b"org.example.dual.LegacyRegistrar\n")
            .expect("write legacy service");
        archive.finish().expect("finish dual jar");
        let dual_jar = dual_path.to_string_lossy().into_owned();
        let dual_cfg = cfg(&[&format!("-Xplugin={dual_jar}")]);
        let dual_resolved = PluginRegistry::with_builtins().resolve(&Activation {
            module_ir_host: ModuleIrHost::Unsubstituted,
            ..activation(&dual_cfg, &[])
        });
        assert_eq!(
            dual_resolved.hosted_jars,
            vec![HostedJar {
                jar: dual_jar.clone(),
                registrars: vec!["org.example.dual.K2Registrar".to_string()],
            }]
        );
        assert_eq!(
            dual_resolved.diagnostics,
            vec![PluginDiagnostic::HostedModuleIr { jar: dual_jar }]
        );
        assert!(!dual_resolved.has_errors());
    }
}
