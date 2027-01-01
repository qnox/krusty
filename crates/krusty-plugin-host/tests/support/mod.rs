//! What the tests of the real host share: one provisioned kotlinc runtime per test process, of the
//! Kotlin release the harness runs the lane under.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use krusty_plugin_host::{provision, Curl, Environment, Host, HostRuntime, Pins, Request};

/// The Kotlin release the real host runs: the one the harness runs this lane under.
pub fn kotlin_version() -> String {
    krusty_core::kotlin_version::environment_release().to_string()
}

/// Provisioned once per test process, so parallel tests do not download the same jars side by side.
pub fn runtime() -> (HostRuntime, Environment) {
    runtime_running_java(8)
}

/// [`runtime`] on a JVM of at least Java `min_java`, for a plugin compiled for a newer class-file
/// version than the compiler needs: Metro's jars are Java 21 class files. Provisioned once per
/// `min_java` and test process.
pub fn runtime_running_java(min_java: u32) -> (HostRuntime, Environment) {
    static RUNTIMES: Mutex<Vec<(u32, (HostRuntime, Environment))>> = Mutex::new(Vec::new());
    let mut runtimes = RUNTIMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, runtime)) = runtimes.iter().find(|(java, _)| *java == min_java) {
        return runtime.clone();
    }
    let env = Environment::from_process().expect("a cache directory");
    let request = Request {
        kotlin_version: &kotlin_version(),
        reason: "the plugin host test",
        min_java,
    };
    let pins = Pins::builtin(&env.platform);
    let runtime = provision(&request, &env, &pins, &Curl, &mut std::io::stderr())
        .unwrap_or_else(|error| panic!("{error}"));
    runtimes.push((min_java, (runtime.clone(), env.clone())));
    (runtime, env)
}

pub fn start(runtime: &HostRuntime, env: &Environment) -> Host {
    Host::start(runtime, env, &mut std::io::stderr()).unwrap_or_else(|error| panic!("{error}"))
}

/// Compiles `sources` against `classpath` into `out` with the runtime's own kotlinc, passing it
/// `arguments` too, such as `-Xplugin`.
pub fn kotlinc(
    runtime: &HostRuntime,
    classpath: &[PathBuf],
    out: &Path,
    sources: &[&Path],
    arguments: &[&std::ffi::OsStr],
) {
    let output = kotlinc_output(runtime, classpath, out, sources, arguments);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// [`kotlinc`] for a compile that may be rejected.
pub fn kotlinc_output(
    runtime: &HostRuntime,
    classpath: &[PathBuf],
    out: &Path,
    sources: &[&Path],
    arguments: &[&std::ffi::OsStr],
) -> std::process::Output {
    let compiler = std::env::join_paths(&runtime.compiler_classpath).unwrap();
    // One short-lived compile per JVM: the C1 compiler and the serial collector cost far less CPU
    // than the defaults here, which is what limits how many of these tests run side by side.
    std::process::Command::new(&runtime.java)
        .args(["-XX:TieredStopAtLevel=1", "-XX:+UseSerialGC"])
        .arg("-cp")
        .arg(&compiler)
        .arg("org.jetbrains.kotlin.cli.jvm.K2JVMCompiler")
        .args([
            "-no-stdlib",
            "-no-reflect",
            "-jvm-target",
            "1.8",
            "-classpath",
        ])
        .arg(std::env::join_paths(classpath).unwrap())
        .arg("-d")
        .arg(out)
        .args(arguments)
        .args(sources)
        .output()
        .unwrap()
}
