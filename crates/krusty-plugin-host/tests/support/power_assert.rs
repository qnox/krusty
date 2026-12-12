use std::sync::Mutex;

use krusty_plugin_host::{provision_artifact, ArtifactPin, Curl, Environment};

use super::support::kotlin_version;

const POWER_ASSERT_PINS: &[(&str, &str, u64)] = &[
    (
        "2.4.21",
        "9dcb128f1129d10efcfd5f951f253894f01c1cfd543b390eec56d5d5f2d57b28",
        420_767,
    ),
    (
        "2.5.0",
        "34cd68b4704b7801d38cc21cade3e9933d49e43ee244848c9a5d523bc72bc644",
        421_452,
    ),
];

/// The pinned `kotlin-power-assert-compiler-plugin-embeddable` Maven artifact for this lane's Kotlin release.
pub fn power_assert_pin() -> ArtifactPin {
    let release = kotlin_version();
    let &(version, sha256, size) = POWER_ASSERT_PINS
        .iter()
        .find(|(version, _, _)| *version == release)
        .unwrap_or_else(|| {
            panic!("no kotlin-power-assert-compiler-plugin-embeddable jar is pinned for Kotlin {release}")
        });
    ArtifactPin {
        group: "org.jetbrains.kotlin".into(),
        artifact: "kotlin-power-assert-compiler-plugin-embeddable".into(),
        version: version.into(),
        sha256: sha256.into(),
        size,
    }
}

/// The pinned `kotlin-power-assert-compiler-plugin-embeddable` jar for this lane's Kotlin release.
pub fn power_assert(env: &Environment) -> String {
    static JAR: Mutex<Option<String>> = Mutex::new(None);
    let mut jar = JAR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = &*jar {
        return existing.clone();
    }
    let pin = power_assert_pin();
    let path = provision_artifact(
        &pin,
        "the plugin host test",
        env,
        &Curl,
        &mut std::io::stderr(),
    )
    .unwrap_or_else(|error| panic!("{error}"))
    .to_string_lossy()
    .into_owned();
    *jar = Some(path.clone());
    path
}
