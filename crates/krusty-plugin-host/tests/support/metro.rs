//! The Metro release the real-host tests load, and its runtime.

use std::sync::OnceLock;

use krusty_plugin_host::{provision_artifact, ArtifactPin, Curl};

use crate::support::runtime_running_java;

/// Metro 1.4.5, the third-party plugin the host is built to run: release, SHA-256 and size.
pub const METRO: (&str, &str, u64) = (
    "1.4.5",
    "e94246f0f3af1f7e8b34d4238f5c95187abf69cb940bf96d239d4a731ebb824e",
    5_966_028,
);

/// The Java Metro's class files need: it is compiled for Java 21.
pub const METRO_JAVA: u32 = 21;

pub fn metro() -> String {
    static JAR: OnceLock<String> = OnceLock::new();
    JAR.get_or_init(|| {
        let (_, env) = runtime_running_java(METRO_JAVA);
        let pin = ArtifactPin {
            group: "dev.zacsweers.metro".into(),
            artifact: "compiler".into(),
            version: METRO.0.into(),
            sha256: METRO.1.into(),
            size: METRO.2,
        };
        provision_artifact(
            &pin,
            "the plugin host test",
            &env,
            &Curl,
            &mut std::io::stderr(),
        )
        .unwrap_or_else(|error| panic!("{error}"))
        .to_string_lossy()
        .into_owned()
    })
    .clone()
}
