//! Out-of-process compiler-plugin host wiring for `krusty-cli`.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use krusty::jvm::compilation_inputs::JvmCompilationInputInventory;
use krusty::kotlin_version::KotlinVersion;
use krusty::plugins::registry::{HostedJar, NativePlugins};
use krusty_plugin_api::fir::{
    DeclarationStatusPlugin, FirQueryPlugin, FunctionTypeKind, ModuleHeaders, ModuleStatuses,
};
use krusty_plugin_api::ir::{ClassName, ModuleIr};
use krusty_plugin_api::{ModuleIrPlugin, ModuleIrRefusal};
use krusty_plugin_host::{
    provision, Curl, Environment, Host, HostError, HostRuntime, LoadedPlugin, Pins, Request,
    SessionRequest, COMPILER_MIN_JAVA,
};

use crate::cli;

pub const IR_GENERATION_EXTENSION: &str = "org.jetbrains.kotlin.irGenerationExtension";
pub const FIR_EXTENSION_REGISTRAR: &str =
    "org.jetbrains.kotlin.fir.extensions.firExtensionRegistrar";
pub const FIR_ADDITIONAL_CHECKERS: &str =
    "org.jetbrains.kotlin.fir.analysis.extensions.FirAdditionalCheckersExtension";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostedPluginFailure {
    Refusal(String),
    CompilationError(String),
}

pub const FIR_STATUS_TRANSFORMER: &str =
    "org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension";
pub const FIR_SAM_CONVERSION_TRANSFORMER: &str =
    "org.jetbrains.kotlin.fir.resolve.FirSamConversionTransformerExtension";
pub const FIR_ASSIGN_ALTERER: &str =
    "org.jetbrains.kotlin.fir.extensions.FirAssignExpressionAltererExtension";
/// What a plugin's FIR extensions share; the host gives it to them itself.
pub const FIR_SESSION_COMPONENT: &str =
    "org.jetbrains.kotlin.fir.extensions.FirExtensionSessionComponent";

pub struct StartedHost {
    /// Shared with the frontend, which asks the plugins' status transformers during analysis.
    pub host: Arc<Mutex<Host>>,
    runtime: HostRuntime,
    /// Whether a plugin registers an IR generation extension, so emission runs through the host.
    pub generates_ir: bool,
    transforms_statuses: bool,
    /// Whether the frontend asks a plugin's FIR extensions about what it checks.
    answers_queries: bool,
    /// Whether the compilation's session is open. It is opened once.
    session_open: bool,
}

struct HostedStatusTransformers(Arc<Mutex<Host>>);

impl std::fmt::Debug for HostedStatusTransformers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HostedStatusTransformers")
    }
}

impl DeclarationStatusPlugin for HostedStatusTransformers {
    fn statuses(&self, module: &ModuleHeaders) -> Result<ModuleStatuses, ModuleIrRefusal> {
        self.0
            .lock()
            .expect("no thread panics while it holds the plugin host")
            .fir_statuses(module)
            .map_err(|error| ModuleIrRefusal {
                message: error.to_string(),
            })
    }
}

struct HostedFirQueries(Arc<Mutex<Host>>);

/// The hosted IR generation extensions. The host is held only while they run: emission checks
/// bodies first, which asks the same host's FIR extensions.
pub struct HostedModuleIr(pub Arc<Mutex<Host>>);

impl ModuleIrPlugin for HostedModuleIr {
    fn transform(&mut self, module: &ModuleIr) -> Result<ModuleIr, ModuleIrRefusal> {
        self.0
            .lock()
            .expect("no thread panics while it holds the plugin host")
            .transform(module)
    }
}

impl std::fmt::Debug for HostedFirQueries {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HostedFirQueries")
    }
}

impl HostedFirQueries {
    fn ask<T>(
        &self,
        question: impl FnOnce(&mut Host) -> Result<T, HostError>,
    ) -> Result<T, ModuleIrRefusal> {
        let mut host = self
            .0
            .lock()
            .expect("no thread panics while it holds the plugin host");
        question(&mut host).map_err(|error| ModuleIrRefusal {
            message: error.to_string(),
        })
    }
}

impl FirQueryPlugin for HostedFirQueries {
    fn sources(&self, module: &ModuleHeaders) -> Result<(), ModuleIrRefusal> {
        self.ask(|host| host.fir_sources(module))
    }

    /// The host loads no plugin that registers a function type kind.
    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal> {
        Ok(Vec::new())
    }

    fn sam_takes_receiver(&self, converted: &ClassName) -> Result<bool, ModuleIrRefusal> {
        self.ask(|host| host.fir_sam_takes_receiver(converted))
    }

    fn alters_assignment(
        &self,
        target: &ClassName,
        writable: bool,
    ) -> Result<bool, ModuleIrRefusal> {
        self.ask(|host| host.fir_alters_assignment(target, writable))
    }
}

/// Whether `loaded` has FIR extensions the frontend runs, which takes the session before analysis.
pub fn runs_in_frontend(loaded: &[LoadedPlugin]) -> bool {
    loaded.iter().any(transforms_statuses) || loaded.iter().any(answers_queries)
}

/// Whether a plugin of `loaded` registers an IR generation extension, so emission runs through the
/// host.
pub fn runs_in_backend(loaded: &[LoadedPlugin]) -> bool {
    loaded.iter().any(generates_ir)
}

/// `native` with the FIR extensions of the plugins `host` has `loaded`, for the frontend to ask.
pub fn attach_frontend(
    host: &Arc<Mutex<Host>>,
    loaded: &[LoadedPlugin],
    native: NativePlugins,
) -> NativePlugins {
    attach(
        host,
        loaded.iter().any(transforms_statuses),
        loaded.iter().any(answers_queries),
        native,
    )
}

fn attach(
    host: &Arc<Mutex<Host>>,
    transforms_statuses: bool,
    answers_queries: bool,
    mut native: NativePlugins,
) -> NativePlugins {
    if transforms_statuses {
        native = native.with_status_plugin(Arc::new(HostedStatusTransformers(Arc::clone(host))));
    }
    if answers_queries {
        native = native.with_query_plugin(Arc::new(HostedFirQueries(Arc::clone(host))));
    }
    native
}

/// Check that every loaded registrar is K2-capable and registers only extensions krusty runs: IR
/// generation, FIR status transformers, and FIR checkers (as Power-Assert registers). FIR
/// extensions that add declarations or supertypes are refused until FIR hosting is wired.
pub fn validate_loaded_plugins(loaded: &[LoadedPlugin]) -> Result<(), String> {
    for plugin in loaded {
        let label = if plugin.plugin_id.is_empty() {
            plugin.registrar.as_str()
        } else {
            plugin.plugin_id.as_str()
        };
        if !plugin.supports_k2 {
            return Err(format!(
                "compiler plugin `{label}` (`{}`) does not support K2",
                plugin.registrar
            ));
        }
        for (point, _) in &plugin.extensions {
            if point != IR_GENERATION_EXTENSION && point != FIR_EXTENSION_REGISTRAR {
                return Err(format!(
                    "krusty's plugin host does not support extension point `{point}` requested by `{label}`"
                ));
            }
        }
        for (ext, _) in &plugin.fir_extensions {
            if ![
                FIR_ADDITIONAL_CHECKERS,
                FIR_STATUS_TRANSFORMER,
                FIR_SAM_CONVERSION_TRANSFORMER,
                FIR_ASSIGN_ALTERER,
                FIR_SESSION_COMPONENT,
            ]
            .contains(&ext.as_str())
            {
                return Err(format!(
                    "krusty's CLI plugin host cannot run FIR extension `{ext}` from `{label}` yet; only IR generation plugins and status transformers are supported"
                ));
            }
        }
        let has_fir_registrar = plugin
            .extensions
            .iter()
            .any(|(point, _)| point == FIR_EXTENSION_REGISTRAR);
        if has_fir_registrar && plugin.fir_extensions.is_empty() {
            return Err(format!(
                "krusty's CLI plugin host cannot verify FIR extensions registered by `{label}`"
            ));
        }
        if !generates_ir(plugin) && !transforms_statuses(plugin) && !answers_queries(plugin) {
            return Err(format!(
                "compiler plugin `{label}` registers no `{IR_GENERATION_EXTENSION}` extension"
            ));
        }
    }
    Ok(())
}

fn generates_ir(plugin: &LoadedPlugin) -> bool {
    plugin
        .extensions
        .iter()
        .any(|(point, _)| point == IR_GENERATION_EXTENSION)
}

fn transforms_statuses(plugin: &LoadedPlugin) -> bool {
    plugin
        .fir_extensions
        .iter()
        .any(|(extension, _)| extension == FIR_STATUS_TRANSFORMER)
}

fn answers_queries(plugin: &LoadedPlugin) -> bool {
    plugin.fir_extensions.iter().any(|(extension, _)| {
        extension == FIR_SAM_CONVERSION_TRANSFORMER || extension == FIR_ASSIGN_ALTERER
    })
}

/// Session classpath for kotlinc: the compilation's effective classpath minus implicit JDK modules
/// and `ct.sym` companions, which kotlinc locates via `-jdk-home`.
pub fn session_classpath(inputs: &JvmCompilationInputInventory) -> Vec<PathBuf> {
    let implicit: HashSet<&std::path::Path> = inputs.implicit_files().collect();
    inputs
        .effective_classpath()
        .iter()
        .filter(|entry| !implicit.contains(entry.as_path()))
        .cloned()
        .collect()
}

/// Format `-jvm-target` from `Options::jvm_target_major` as kotlinc spells it.
pub fn jvm_target_string(jvm_target_major: Option<u16>) -> String {
    match jvm_target_major {
        None | Some(52) => "1.8".to_string(),
        Some(major) => major.saturating_sub(44).to_string(),
    }
}

pub fn start_hosted_plugins(
    kotlin_version: KotlinVersion,
    hosted_jars: &[HostedJar],
    hosted_options: &[String],
    stderr: &mut dyn Write,
) -> Result<StartedHost, HostedPluginFailure> {
    let mut entries = Vec::new();
    let mut seen_entries = HashSet::new();
    let mut registrars = Vec::new();
    let mut seen_registrars = HashSet::new();
    for hosted in hosted_jars {
        if seen_entries.insert(hosted.jar.clone()) {
            entries.push(hosted.jar.clone());
        }
        for registrar in &hosted.registrars {
            if seen_registrars.insert(registrar.clone()) {
                registrars.push(registrar.clone());
            }
        }
    }
    let names = entries
        .iter()
        .map(|entry| {
            std::path::Path::new(entry)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| entry.clone())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let reason = format!("the compiler plugin(s) {names}");
    let version = kotlin_version.to_string();
    let env = Environment::from_process().ok_or_else(|| {
        HostedPluginFailure::Refusal(
            "cannot determine a cache directory for krusty's plugin host (set KRUSTY_CACHE_DIR or HOME)"
                .to_string(),
        )
    })?;
    let pins = Pins::builtin(&env.platform);
    let runtime = provision(
        &Request {
            kotlin_version: &version,
            reason: &reason,
            min_java: COMPILER_MIN_JAVA,
        },
        &env,
        &pins,
        &Curl,
        stderr,
    )
    .map_err(|error| HostedPluginFailure::Refusal(error.to_string()))?;

    let mut host = Host::start(&runtime, &env, stderr)
        .map_err(|error| HostedPluginFailure::Refusal(error.to_string()))?;
    let loaded = host
        .load_registrars(&entries, &registrars, hosted_options)
        .map_err(|error| match error {
            HostError::Plugin { message }
                if message.contains("legacy ComponentRegistrar")
                    || message.contains("does not declare the requested registrar") =>
            {
                HostedPluginFailure::Refusal(message)
            }
            HostError::Plugin { message } => HostedPluginFailure::CompilationError(message),
            other => HostedPluginFailure::Refusal(other.to_string()),
        })?;
    validate_loaded_plugins(&loaded).map_err(HostedPluginFailure::Refusal)?;
    Ok(StartedHost {
        generates_ir: loaded.iter().any(generates_ir),
        transforms_statuses: loaded.iter().any(transforms_statuses),
        answers_queries: loaded.iter().any(answers_queries),
        host: Arc::new(Mutex::new(host)),
        runtime,
        session_open: false,
    })
}

impl StartedHost {
    /// The plugins' status transformers, for the frontend to ask, when any plugin registers one.
    /// Whether the frontend asks the plugins anything, which takes the session before analysis.
    pub fn runs_in_frontend(&self) -> bool {
        self.transforms_statuses || self.answers_queries
    }

    /// `native` with the plugins' FIR extensions for the frontend to ask.
    pub fn attach_frontend(&self, native: NativePlugins) -> NativePlugins {
        attach(
            &self.host,
            self.transforms_statuses,
            self.answers_queries,
            native,
        )
    }

    /// Opens the compilation's kotlinc session, unless it is open already. Status transformers
    /// run over it, so it is needed before analysis; IR generation needs it after.
    pub fn open_session(
        &mut self,
        opts: &cli::Options,
        inputs: &JvmCompilationInputInventory,
    ) -> Result<(), HostedPluginFailure> {
        if self.session_open {
            return Ok(());
        }
        if opts.no_jdk {
            return Err(HostedPluginFailure::Refusal(
                "hosted compiler plugins require a JDK (-no-jdk is not supported)".to_string(),
            ));
        }
        let jdk_home = opts
            .jdk_home
            .clone()
            .or_else(|| std::env::var_os("JAVA_HOME").map(PathBuf::from))
            .unwrap_or_else(|| self.runtime.java_home.clone());
        self.host
            .lock()
            .expect("no thread panics while it holds the plugin host")
            .open_session(&SessionRequest {
                classpath: session_classpath(inputs),
                jdk_home,
                module_name: opts.module_name.clone(),
                language_version: opts.language_settings.language_version.to_string(),
                api_version: opts.language_settings.api_version.to_string(),
                jvm_target: jvm_target_string(opts.jvm_target_major),
            })
            .map_err(|error| HostedPluginFailure::Refusal(error.to_string()))?;
        self.session_open = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded_plugin(
        supports_k2: bool,
        extensions: Vec<(&str, u32)>,
        fir_extensions: Vec<(&str, u32)>,
    ) -> LoadedPlugin {
        LoadedPlugin {
            registrar: "org.example.Registrar".to_string(),
            plugin_id: "org.example".to_string(),
            supports_k2,
            extensions: extensions
                .into_iter()
                .map(|(point, count)| (point.to_string(), count))
                .collect(),
            fir_extensions: fir_extensions
                .into_iter()
                .map(|(ext, count)| (ext.to_string(), count))
                .collect(),
        }
    }

    #[test]
    fn validate_loaded_plugins_accepts_ir_and_additional_checkers_and_refuses_semantic_fir() {
        assert!(validate_loaded_plugins(&[loaded_plugin(
            true,
            vec![(IR_GENERATION_EXTENSION, 1)],
            vec![],
        )])
        .is_ok());

        assert!(validate_loaded_plugins(&[loaded_plugin(
            true,
            vec![(IR_GENERATION_EXTENSION, 1), (FIR_EXTENSION_REGISTRAR, 1),],
            vec![(FIR_ADDITIONAL_CHECKERS, 1)],
        )])
        .is_ok());

        let k1_err = validate_loaded_plugins(&[loaded_plugin(
            false,
            vec![(IR_GENERATION_EXTENSION, 1)],
            vec![],
        )])
        .unwrap_err();
        assert!(k1_err.contains("K2"), "{k1_err}");

        let fir_err = validate_loaded_plugins(&[loaded_plugin(
            true,
            vec![(IR_GENERATION_EXTENSION, 1), (FIR_EXTENSION_REGISTRAR, 1)],
            vec![(
                "org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension",
                1,
            )],
        )])
        .unwrap_err();
        assert!(
            fir_err.contains("FirDeclarationGenerationExtension"),
            "{fir_err}"
        );

        let missing_ir_err = validate_loaded_plugins(&[loaded_plugin(
            true,
            vec![(FIR_EXTENSION_REGISTRAR, 1)],
            vec![(FIR_ADDITIONAL_CHECKERS, 1)],
        )])
        .unwrap_err();
        assert!(
            missing_ir_err.contains(IR_GENERATION_EXTENSION),
            "{missing_ir_err}"
        );
    }

    #[test]
    fn jvm_target_string_maps_class_major_versions() {
        assert_eq!(jvm_target_string(None), "1.8");
        assert_eq!(jvm_target_string(Some(52)), "1.8");
        assert_eq!(jvm_target_string(Some(53)), "9");
        assert_eq!(jvm_target_string(Some(65)), "21");
        assert_eq!(jvm_target_string(Some(69)), "25");
    }

    #[test]
    fn session_classpath_excludes_implicit_jdk_files() {
        let root = std::env::temp_dir().join(format!("krusty-session-cp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let jdk = root.join("jdk");
        std::fs::create_dir_all(jdk.join("lib")).unwrap();
        let modules = jdk.join("lib/modules");
        std::fs::write(&modules, b"").unwrap();
        let stdlib = root.join("kotlin-stdlib.jar");
        std::fs::write(&stdlib, b"").unwrap();
        let user = root.join("user.jar");
        std::fs::write(&user, b"").unwrap();
        let inputs = JvmCompilationInputInventory::from_explicit_classpath_and_jdk(
            &[user.clone(), stdlib.clone()],
            Some(&jdk),
        );
        let session_cp = session_classpath(&inputs);
        assert_eq!(session_cp, vec![user, stdlib]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
