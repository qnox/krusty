//! What a compiler driver does with the plugin switches of its command line: resolve them against
//! krusty's extension registry, the same way for every driver that takes them.

use super::cli::PluginConfig;
use super::registry::{Activation, NativePlugins, PluginRegistry};

/// What krusty does with the compiler plugins a command line requests.
pub struct PluginResolution {
    /// The native extensions to run in place of the requested plugin jars.
    pub native: NativePlugins,
    /// Printed as `info:` — a plugin krusty substitutes with its own implementation.
    pub notes: Vec<String>,
    /// Printed as `error:` — any one fails the compilation before it starts.
    pub errors: Vec<String>,
}

/// Resolve `plugins` against krusty's extension registry, which alone knows which plugins krusty
/// implements. A jar that does not exist is kotlinc's own error; a plugin krusty can neither
/// substitute nor host is an error too, because ignoring it would compile silently wrong code. A
/// command-line driver runs no codegen host, so a KSP request is refused as well.
pub fn resolve(
    plugins: &PluginConfig,
    classpath: &[String],
    module_name: &str,
    reproduced_releases: &[&str],
) -> PluginResolution {
    let missing = plugin_jar_problems(plugins);
    if !missing.is_empty() {
        return PluginResolution {
            native: NativePlugins::none(),
            notes: Vec::new(),
            errors: missing,
        };
    }
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: plugins,
        classpath,
        module_name,
        codegen_host: false,
        module_ir_host: false,
        reproduced_releases,
    });
    let (errors, notes) = resolved
        .diagnostics
        .iter()
        .partition::<Vec<_>, _>(|diagnostic| diagnostic.is_error());
    PluginResolution {
        native: resolved.native,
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
