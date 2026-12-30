//! Out-of-process compiler-plugin host helper shared by the conformance box lanes when a case
//! requests a plugin jar krusty hosts via `krusty_plugin_host`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use krusty::kotlin_version::KotlinVersion;
use krusty::plugins::registry::HostedJar;
use krusty_plugin_host::{
    provision, Curl, Environment, Host, HostRuntime, LoadedPlugin, Pins, Request, SessionRequest,
    COMPILER_MIN_JAVA,
};

/// Provision the host's toolchain for `version`, so a measurement can tell a host that cannot be
/// set up from a plugin the host refuses.
pub(crate) fn provision_runtime(version: KotlinVersion) -> Result<(), String> {
    runtime_for(version).map(drop)
}

fn runtime_for(version: KotlinVersion) -> Result<(HostRuntime, Environment), String> {
    static RUNTIMES: OnceLock<Mutex<HashMap<KotlinVersion, (HostRuntime, Environment)>>> =
        OnceLock::new();
    let cache = RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(cached) = guard.get(&version) {
            return Ok(cached.clone());
        }
    }
    let env = Environment::from_process()
        .ok_or_else(|| "cannot determine plugin-host cache directory".to_string())?;
    let release = version.to_string();
    let request = Request {
        kotlin_version: &release,
        reason: "conformance box plugin hosting",
        min_java: COMPILER_MIN_JAVA,
    };
    let pins = Pins::builtin(&env.platform);
    let runtime = provision(&request, &env, &pins, &Curl, &mut std::io::stderr())
        .map_err(|error| error.to_string())?;
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = guard.entry(version).or_insert((runtime, env));
    Ok(entry.clone())
}

fn is_stdlib_jar(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("kotlin-stdlib") && name.ends_with(".jar"))
}

fn is_jdk_boot_entry(path: &Path) -> bool {
    let is_modules = path.file_name().is_some_and(|name| name == "modules")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "lib");
    is_modules || path.file_name().is_some_and(|name| name == "rt.jar")
}

pub(crate) struct HostConfig<'a> {
    pub(crate) hosted_jars: &'a [HostedJar],
    pub(crate) plugin_options: &'a [String],
    pub(crate) extra_classpath: &'a [PathBuf],
    pub(crate) module_name: &'a str,
    pub(crate) language_version: &'a str,
    pub(crate) api_version: &'a str,
    pub(crate) jvm_target: &'a str,
}

/// Start a module-IR plugin host for `version`, load `hosted_jars` with `plugin_options`, and open
/// a session over the provisioned compiler stdlib plus any non-JDK `extra_classpath` entries.
pub(crate) fn start_host(version: KotlinVersion, config: HostConfig<'_>) -> Result<Host, String> {
    start_host_with_plugins(version, config).map(|(host, _)| host)
}

/// [`start_host`], with what the host loaded, which says what the frontend asks it.
pub(crate) fn start_host_with_plugins(
    version: KotlinVersion,
    config: HostConfig<'_>,
) -> Result<(Host, Vec<LoadedPlugin>), String> {
    let (runtime, env) = runtime_for(version)?;
    let mut host =
        Host::start(&runtime, &env, &mut std::io::stderr()).map_err(|error| error.to_string())?;
    let mut entries = Vec::new();
    let mut seen_entries = HashSet::new();
    for hosted in config.hosted_jars {
        if seen_entries.insert(hosted.jar.clone()) {
            entries.push(hosted.jar.clone());
        }
    }
    let loaded = host
        .load(&entries, config.plugin_options)
        .map_err(|error| error.to_string())?;

    let expected_stdlib = format!("kotlin-stdlib-{}.jar", runtime.kotlin_version);
    let stdlib = runtime
        .compiler_classpath
        .iter()
        .find(|entry| entry.ends_with(&expected_stdlib))
        .ok_or_else(|| format!("plugin host runtime missing {expected_stdlib}"))?
        .clone();
    let mut classpath = vec![stdlib];
    for entry in config.extra_classpath {
        if !is_jdk_boot_entry(entry) && !is_stdlib_jar(entry) && !classpath.contains(entry) {
            classpath.push(entry.clone());
        }
    }
    host.open_session(&SessionRequest {
        classpath,
        jdk_home: runtime.java_home,
        module_name: config.module_name.to_string(),
        language_version: config.language_version.to_string(),
        api_version: config.api_version.to_string(),
        jvm_target: config.jvm_target.to_string(),
    })
    .map_err(|error| error.to_string())?;
    Ok((host, loaded))
}
