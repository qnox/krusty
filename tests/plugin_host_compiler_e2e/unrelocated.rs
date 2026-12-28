//! A plugin jar of kotlinc's distribution is built against kotlinc's own compiler, which names
//! IntelliJ's classes where the embeddable compiler the host runs has them relocated.

use std::path::Path;

use super::super::common;
use super::support::{kotlinc, runtime, start};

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

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn relocating_a_plugin_class_keeps_its_strings_and_its_code_source() {
    let compiler = common::kotlin_compiler_jar().expect("the reference kotlinc distribution");
    let (runtime, env) = runtime();
    let plugin = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-host-unrelocated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&plugin);
    let source = Path::new(krusty::toolchain::checkout_root())
        .join("crates/krusty-plugin-host/tests/fixtures/unrelocated/Unrelocated.kt");
    kotlinc(
        &runtime,
        &[compiler, common::stdlib_jar()],
        &plugin,
        &[source.as_path()],
        &[],
    );
    let services = plugin.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.unrelocated.UnrelocatedRegistrar",
    )
    .unwrap();
    let mut host = start(&runtime, &env);
    let error = host
        .load(&[plugin.to_string_lossy().into_owned()], &[])
        .unwrap_err()
        .to_string();
    let entry = plugin.file_name().unwrap().to_string_lossy();
    assert_eq!(
        error,
        format!(
            "java.lang.IllegalStateException: named=com/intellij/psi/PsiElement \
             described=Lcom/intellij/psi/PsiElement; \
             linked=org.jetbrains.kotlin.com.intellij.psi.PsiElement from={entry} \
             (at fixture.unrelocated.UnrelocatedRegistrar.registerExtensions(Unrelocated.kt:23))"
        )
    );
}
