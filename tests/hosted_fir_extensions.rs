//! kotlinc's frontend plugins running as their own jars in krusty's plugin host, where krusty's
//! frontend asks their FIR extensions what its native passes would decide themselves. Every class
//! krusty emits must equal kotlinc's byte for byte, and `box()` must return `OK`.

use super::assignment_program;
use super::box_jvm_compile::{compile_box_case, HOSTED_PLUGINS, PLUGIN_ARGS};
use super::common;
use super::compiler_plugin_reference::{
    classes_in, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};
use super::sam_with_receiver_program;
use std::path::PathBuf;

/// One program compiled by both compilers with the plugin `jar`, krusty running it in its host.
struct Hosted<'a> {
    fixture: &'a str,
    jar: &'a str,
    plugin_id: &'a str,
    option: &'a str,
    program: &'a str,
    library: Option<PathBuf>,
}

impl Hosted<'_> {
    fn matches_kotlinc(self) {
        let Hosted {
            fixture,
            jar,
            plugin_id,
            option,
            program,
            library,
        } = self;
        let arguments = format!(
            "-Xplugin={} -P plugin:{plugin_id}:{option}",
            kotlinc_plugin_jar(jar).display()
        );
        // Both compilers read the same file: the directives are comments to kotlinc, and they count
        // in the line numbers.
        let source = format!("{HOSTED_PLUGINS}\n{PLUGIN_ARGS} {arguments}\n{program}");
        let library: Vec<PathBuf> = library.into_iter().collect();
        let reference = PluginFixture::new(fixture).kotlinc(
            "main",
            &[("Main.kt", &source)],
            &library,
            &plugin_switches(jar, plugin_id, &[option]),
        );
        let mut classpath = vec![common::stdlib_jar()];
        classpath.extend(library);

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
}

/// sam-with-receiver's `FirSamConversionTransformer`, over Java and Kotlin interfaces: the classpath
/// ones and the module's own.
#[test]
fn a_hosted_sam_conversion_transformer_gives_the_receiver_like_kotlinc() {
    Hosted {
        fixture: "hosted-sam-with-receiver",
        jar: "sam-with-receiver-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.samWithReceiver",
        option: "annotation=j.WithReceiver",
        program: sam_with_receiver_program::MAIN,
        library: Some(sam_with_receiver_program::java_library()),
    }
    .matches_kotlinc();
}

/// assignment's `FirAssignExpressionAlterer` over the module's own annotated classes, their
/// supertypes included.
#[test]
fn a_hosted_assignment_alterer_calls_assign_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=k.Assignable",
        program: assignment_program::KOTLIN_MAIN,
        library: None,
    }
    .matches_kotlinc();
}

/// The same alterer over a classpath class: a final Java field and a getter without a setter.
#[test]
fn a_hosted_assignment_alterer_reaches_java_declarations_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment-java",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=j.Assign",
        program: assignment_program::JAVA_MAIN,
        library: Some(assignment_program::java_library()),
    }
    .matches_kotlinc();
}
