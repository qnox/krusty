//! kotlinc's sam-with-receiver compiler plugin, as krusty's native pass.
//!
//! `-Xplugin=sam-with-receiver-compiler-plugin.jar
//! -P plugin:org.jetbrains.kotlin.samWithReceiver:annotation=<fqname>` makes a lambda converted to
//! an interface that carries the annotation take the abstract method's first parameter as its
//! receiver (`this`) rather than as `it`. Only an annotation the interface declaring the method
//! carries itself counts: not a meta-annotation, not one on a subinterface. Java and Kotlin
//! interfaces alike, through a SAM-converted argument and a SAM constructor. Every class krusty
//! emits must equal the reference compiler's byte for byte, and `box()` must return `OK`.

use super::common;
use super::compiler_plugin_fixture::{
    assert_same_classes_and_box, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};
use super::sam_with_receiver_program::{java_library, MAIN};

const SAM_WITH_RECEIVER_ID: &str = "org.jetbrains.kotlin.samWithReceiver";

fn sam_with_receiver_switches(options: &[&str]) -> Vec<String> {
    plugin_switches(
        "sam-with-receiver-compiler-plugin.jar",
        SAM_WITH_RECEIVER_ID,
        options,
    )
}

/// Annotated Java and Kotlin interfaces, one inheriting its annotated method, and the shapes the
/// convention leaves alone: a meta-annotation, an annotated subinterface of an unannotated method,
/// a method with no parameters.
#[test]
fn sam_conversions_take_the_receiver_like_kotlinc() {
    let fixture = PluginFixture::new("sam-with-receiver");
    let library = java_library();
    let sources = [("Main.kt", MAIN)];
    let switches = sam_with_receiver_switches(&["annotation=j.WithReceiver"]);
    let classpath = [library.clone()];
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar(), library]);
}

/// The modern plugin syntax attaches its options to the jar registration rather than spelling the
/// plugin id in a separate `-P` switch. It must configure the same native implementation.
#[test]
fn modern_syntax_options_match_kotlinc() {
    let fixture = PluginFixture::new("sam-with-receiver-modern-syntax");
    let library = java_library();
    let sources = [("Main.kt", MAIN)];
    let switches = vec![format!(
        "-Xcompiler-plugin={}=annotation=j.WithReceiver",
        kotlinc_plugin_jar("sam-with-receiver-compiler-plugin.jar").display()
    )];
    let classpath = [library.clone()];
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar(), library]);
}
