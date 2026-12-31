//! The session the tests open: the harness release's standard library and the runtime's JDK.

use std::path::PathBuf;

use krusty_plugin_host::{HostRuntime, SessionRequest};

use crate::support::kotlin_version;

/// The standard library of the runtime's release, a session's usual classpath.
pub fn stdlib(runtime: &HostRuntime) -> PathBuf {
    runtime
        .compiler_classpath
        .iter()
        .find(|jar| jar.ends_with(format!("kotlin-stdlib-{}.jar", kotlin_version())))
        .unwrap()
        .clone()
}

pub fn session(runtime: &HostRuntime, classpath: Vec<PathBuf>) -> SessionRequest {
    SessionRequest {
        classpath,
        jdk_home: runtime.java_home.clone(),
        module_name: "main".into(),
        language_version: "2.4".into(),
        api_version: "2.4".into(),
        jvm_target: "1.8".into(),
    }
}
