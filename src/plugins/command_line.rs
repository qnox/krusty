//! What a compiler driver does with the plugin switches of its command line: resolve them against
//! krusty's extension registry, the same way for every driver that takes them.

use super::cli::PluginConfig;
use super::registry::{Activation, HostedJar, ModuleIrHost, NativePlugins, PluginRegistry};

/// What krusty does with the compiler plugins a command line requests.
pub struct PluginResolution {
    /// The native extensions to run in place of the requested plugin jars.
    pub native: NativePlugins,
    /// Compiler-plugin jars krusty does not reimplement, with the registrars to host.
    pub hosted_jars: Vec<HostedJar>,
    /// Legacy `-P plugin:<id>:<key>=<value>` options for [`Self::hosted_jars`].
    pub hosted_options: Vec<String>,
    /// Printed as `info:` — a plugin krusty substitutes or hosts.
    pub notes: Vec<String>,
    /// Printed as `error:` — any one fails the compilation before it starts.
    pub errors: Vec<String>,
}

/// Resolve `plugins` against krusty's extension registry, which alone knows which plugins krusty
/// implements, without a module-IR host.
pub fn resolve(
    plugins: &PluginConfig,
    classpath: &[String],
    module_name: &str,
    reproduced_releases: &[&str],
) -> PluginResolution {
    resolve_with_host(
        plugins,
        classpath,
        module_name,
        reproduced_releases,
        ModuleIrHost::Absent,
    )
}

/// Resolve `plugins` against krusty's extension registry with an active module-IR host that runs
/// unknown plugin jars out-of-process.
pub fn resolve_with_module_ir_host(
    plugins: &PluginConfig,
    classpath: &[String],
    module_name: &str,
    reproduced_releases: &[&str],
) -> PluginResolution {
    resolve_with_host(
        plugins,
        classpath,
        module_name,
        reproduced_releases,
        ModuleIrHost::Unsubstituted,
    )
}

fn resolve_with_host(
    plugins: &PluginConfig,
    classpath: &[String],
    module_name: &str,
    reproduced_releases: &[&str],
    module_ir_host: ModuleIrHost,
) -> PluginResolution {
    let missing = plugin_jar_problems(plugins);
    if !missing.is_empty() {
        return PluginResolution {
            native: NativePlugins::none(),
            hosted_jars: Vec::new(),
            hosted_options: Vec::new(),
            notes: Vec::new(),
            errors: missing,
        };
    }
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: plugins,
        classpath,
        module_name,
        codegen_host: false,
        module_ir_host,
        reproduced_releases,
    });
    let (errors, notes) = resolved
        .diagnostics
        .iter()
        .partition::<Vec<_>, _>(|diagnostic| diagnostic.is_error());
    PluginResolution {
        native: resolved.native,
        hosted_jars: resolved.hosted_jars,
        hosted_options: resolved.hosted_options,
        notes: notes.iter().map(|note| note.message()).collect(),
        errors: errors.iter().map(|error| error.message()).collect(),
    }
}

/// kotlinc refuses a plugin jar that does not exist, in these words (measured on 2.4.20): the legacy
/// syntax per entry, the modern one per plugin classpath.
fn plugin_jar_problems(plugins: &PluginConfig) -> Vec<String> {
    let exists = |jar: &String| std::path::Path::new(jar).exists();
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
