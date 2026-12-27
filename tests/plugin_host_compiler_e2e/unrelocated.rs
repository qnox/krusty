//! A plugin jar of kotlinc's distribution is built against kotlinc's own compiler, which names
//! IntelliJ's classes where the embeddable compiler the host runs has them relocated.

use super::super::common;
use super::support::{runtime, start};

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_loads_a_plugin_jar_of_kotlincs_distribution() {
    let jar = common::kotlinc_lib_dir()
        .expect("the reference kotlinc distribution")
        .join("parcelize-compiler.jar");
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    let loaded = host
        .load(&[jar.to_string_lossy().into_owned()], &[])
        .unwrap_or_else(|error| panic!("{error}"));
    let registrars: Vec<&str> = loaded
        .iter()
        .map(|plugin| plugin.registrar.as_str())
        .collect();
    assert_eq!(
        registrars,
        ["org.jetbrains.kotlin.parcelize.ParcelizeComponentRegistrar"]
    );
}
