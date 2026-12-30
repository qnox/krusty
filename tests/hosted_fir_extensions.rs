//! kotlinc's frontend plugins running as their own jars in krusty's plugin host, where krusty's
//! frontend asks their FIR extensions what its native passes would decide themselves. Every class
//! krusty emits must equal kotlinc's byte for byte, and `box()` must return `OK`.

use super::box_jvm_compile::{compile_box_case, HOSTED_PLUGINS, PLUGIN_ARGS};
use super::common;
use super::compiler_plugin_reference::{
    classes_in, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};
use super::sam_with_receiver_program::{java_library, MAIN};

/// sam-with-receiver's `FirSamConversionTransformer`, over Java and Kotlin interfaces: the classpath
/// ones and the module's own.
#[test]
fn a_hosted_sam_conversion_transformer_gives_the_receiver_like_kotlinc() {
    let jar = "sam-with-receiver-compiler-plugin.jar";
    let id = "org.jetbrains.kotlin.samWithReceiver";
    let options = ["annotation=j.WithReceiver"];
    let library = java_library();
    let classpath = [common::stdlib_jar(), library.clone()];
    let arguments = format!(
        "-Xplugin={} -P plugin:{id}:{}",
        kotlinc_plugin_jar(jar).display(),
        options[0]
    );
    // Both compilers read the same file: the directives are comments to kotlinc, and they count in
    // the line numbers.
    let source = format!("//{HOSTED_PLUGINS}\n{PLUGIN_ARGS} {arguments}\n{MAIN}");
    let reference = PluginFixture::new("hosted-sam-with-receiver").kotlinc(
        "main",
        &[("Main.kt", &source)],
        &[library],
        &plugin_switches(jar, id, &options),
    );

    let jdk = common::jdk_modules();
    let compiled = compile_box_case(&source, "Main", &classpath, Some(&jdk), &|_| {})
        .unwrap_or_else(|failure| panic!("krusty rejected the program: {failure:?}"));

    let mut actual = compiled.flat;
    actual.sort_by(|left, right| left.0.cmp(&right.0));
    let expected = classes_in(&reference);
    assert_eq!(
        actual.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        expected.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        "krusty emitted a different class set"
    );
    for ((name, actual), (_, expected)) in actual.iter().zip(&expected) {
        assert!(actual == expected, "{name}.class differs from kotlinc's");
    }
    let box_class = common::find_box_class(&actual).expect("a class declaring box()");
    assert_eq!(
        common::run_box(&actual, &box_class, &classpath).as_deref(),
        Some("OK")
    );
}
