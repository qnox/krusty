//! Runtime behavior of `CallableReferencesToContextual` property references: the bound context
//! values travel in the carrier's `boundContextArguments`, a field of the 2.5 JVM runtime library,
//! so the program runs against Kotlin 2.5.0's stdlib and must match kotlinc's build of it.

use crate::common;
use krusty::kotlin_version::KotlinVersion;
use std::path::{Path, PathBuf};

// PLATFORM-SPECIFIC: this pins the JVM `boundContextArguments` carrier of compiled references,
// which exists only in the 2.5 JVM runtime library; a portable program cannot observe it.
const RELEASE: KotlinVersion = KotlinVersion::V2_5_0;

/// The program as the JVM runner compiles it: the portable `OPTIONAL_JVM_INLINE_ANNOTATION`
/// placeholder expanded, since both compilers here are handed the source directly.
fn jvm_program(source: &str) -> String {
    krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm)
}

fn release_stdlib() -> PathBuf {
    common::kotlinc_server::kotlinc_lib_for_release(&RELEASE.to_string())
        .expect("the Kotlin 2.5.0 distribution")
        .join("kotlin-stdlib.jar")
}

fn compile_kotlinc_release(work: &Path, source: &str, stdlib: &Path) -> PathBuf {
    let main = work.join("Main.kt");
    std::fs::write(&main, source).expect("write reference fixture");
    let output = work.join("out");
    let mut args = vec![main.to_string_lossy().into_owned()];
    args.extend(["-d".to_string(), output.to_string_lossy().into_owned()]);
    args.extend(common::language_directives::kotlinc_args(source));
    args.extend(["-cp".to_string(), stdlib.to_string_lossy().into_owned()]);
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&RELEASE.to_string(), &args)
            .expect("the Kotlin 2.5.0 compiler");
    assert_eq!(
        code, 0,
        "kotlinc {RELEASE} rejected the fixture: {diagnostics}"
    );
    output
}

fn compile_krusty_release(source: &str, stem: &str, stdlib: &Path) -> Vec<(String, Vec<u8>)> {
    let language = krusty::language_version::LanguageVersion::default_for(RELEASE);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(RELEASE, language, None, &[])
            .expect("Kotlin 2.5.0 language settings");
    common::compile_in_process_files_language_settings(
        &[(&format!("{stem}.kt"), source)],
        &[stdlib.to_path_buf()],
        Some(common::jdk_modules().as_path()),
        &settings,
        Some(language.metadata_version()),
    )
    .unwrap_or_else(|| panic!("{stem}: Krusty compiles under Kotlin {RELEASE}"))
}

fn expect_same_as_kotlinc_release(source: &str, stem: &str) {
    let source = &jvm_program(source);
    let work = common::scratch_dir().expect("cannot allocate reference-runtime fixture");
    let stdlib = release_stdlib();
    let output = compile_kotlinc_release(&work, source, &stdlib);
    let reference = common::run_box(
        &[],
        "MainKt",
        &[output, stdlib.clone(), common::jdk_modules()],
    )
    .expect("run kotlinc-built box fixture");
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(
        reference, "OK",
        "{stem}: kotlinc {RELEASE} fixture must succeed"
    );
    let classes = compile_krusty_release(source, stem, &stdlib);
    let krusty = common::run_box(&classes, &format!("{stem}Kt"), &[stdlib])
        .expect("run Krusty-built box fixture");
    assert_eq!(
        krusty, reference,
        "{stem}: krusty and kotlinc results differ"
    );
}

#[test]
fn contextual_references_name_their_constructor_context_parameter_like_kotlinc() {
    let source = r#"// LANGUAGE: +ContextParameters +CallableReferencesToContextual
        context(prefix: String)
        fun text(): String = prefix

        context(prefix: String)
        val value: String get() = prefix

        fun box(): String = with("O") { ::text }() + with("K") { ::value }.get()
    "#;
    let work = common::scratch_dir().expect("contextual reference fixture directory");
    let stdlib = release_stdlib();
    let output = compile_kotlinc_release(&work, source, &stdlib);
    let classes = compile_krusty_release(source, "Main", &stdlib);
    let context_parameter = |bytes: &[u8]| {
        krusty::jvm::classreader::read_method_code(bytes, "<init>", "([Ljava/lang/Object;)V")
            .expect("contextual reference constructor")
            .locals
            .into_iter()
            .find(|local| local.slot == 1 && local.descriptor == "[Ljava/lang/Object;")
            .expect("context constructor parameter")
            .name
    };
    for class in ["MainKt$box$1$1", "MainKt$box$2$1"] {
        let expected = std::fs::read(output.join(format!("{class}.class")))
            .expect("kotlinc's contextual reference class");
        let (_, actual) = classes
            .iter()
            .find(|(name, _)| name == class)
            .expect("Krusty's contextual reference class");
        assert_eq!(context_parameter(actual), context_parameter(&expected));
    }
    let _ = std::fs::remove_dir_all(work);
}

/// Top-level, member and extension properties, read-only and mutable, bound and unbound: krusty's
/// whole result equals kotlinc's, and both are `OK`.
#[test]
fn property_references_bind_their_context_arguments() {
    let source = include_str!("box_regressions/contextParameters/contextualPropertyReferences.kt");
    expect_same_as_kotlinc_release(source, "ContextualPropertyReferences");
}

/// An inline getter is spliced into the carrier's own `get`, which reads its context arguments
/// from `boundContextArguments` ahead of the receiver.
#[test]
fn inline_getters_of_contextual_properties_read_their_bound_contexts() {
    let source =
        include_str!("box_regressions/contextParameters/contextualInlinePropertyReferences.kt");
    expect_same_as_kotlinc_release(source, "ContextualInlinePropertyReferences");
}

/// A value-class context argument travels to the accessor as its carrier, and the accessor's name
/// takes the value-class hash over its declared contexts and extension receiver: top-level, member
/// and extension properties, read-only and mutable, give kotlinc's own result.
#[test]
fn value_class_context_arguments_reach_their_accessors_as_carriers() {
    let source =
        include_str!("box_regressions/contextParameters/valueClassContextPropertyReferences.kt");
    expect_same_as_kotlinc_release(source, "ValueClassContextPropertyReferences");
}

/// The accessor's name hashes its result as well when that is a value class, even one over a
/// scalar that stays boxed, and a value-class extension receiver follows the contexts: a nullable
/// result, a member of that type, and extension properties on a value class, read and written.
#[test]
fn value_class_context_property_results_and_receivers_follow_their_declarations() {
    let source = include_str!(
        "box_regressions/contextParameters/valueClassContextPropertyReferenceResults.kt"
    );
    expect_same_as_kotlinc_release(source, "ValueClassContextPropertyReferenceResults");
}

/// A function reference binds a nullable value-class context. One over a reference carrier reaches
/// the declaration unboxed, with `null` staying `null`; one over a scalar stays boxed, so the
/// carrier reads its context as the box (`checkcast`), never through `Number` and `box-impl`.
#[test]
fn nullable_value_class_contexts_reach_function_references_as_their_declarations_take_them() {
    let source = include_str!(
        "box_regressions/contextParameters/contextualReferenceNullableValueClassContext.kt"
    );
    expect_same_as_kotlinc_release(source, "ContextualReferenceNullableValueClassContext");
}

/// A `@JvmStatic` property of a named object has static accessors, so a reference to it with a
/// bound receiver and context argument calls them as statics, after evaluating the receiver once.
#[test]
fn jvm_static_object_property_references_call_static_accessors() {
    let source =
        include_str!("box_regressions/contextParameters/contextualJvmStaticObjectProperty.kt");
    expect_same_as_kotlinc_release(source, "ContextualJvmStaticObjectProperty");
}

/// References to local functions with context parameters bind the context arguments where the
/// reference is written, beside the locals the function captures.
#[test]
fn local_function_references_bind_their_context_arguments() {
    let source =
        include_str!("box_regressions/contextParameters/localFunctionContextReferences.kt");
    expect_same_as_kotlinc_release(source, "LocalFunctionContextReferences");
}

/// A local function capturing a mutable local, an outer context parameter and its own context
/// parameter, referenced as a function value.
#[test]
fn local_function_references_mix_captures_and_context_arguments() {
    let source =
        include_str!("box_regressions/contextParameters/localFunctionMixedCaptureReferences.kt");
    expect_same_as_kotlinc_release(source, "LocalFunctionMixedCaptureReferences");
}

/// The JVM carrier of that reference stores the captured `Ref` and the outer context value as
/// fields and hands the bound context argument over as `boundContextArguments`.
#[test]
fn local_function_reference_carrier_matches_kotlinc() {
    let source = include_str!("contextual_references/localFunctionMixedCaptureCarrier.kt");
    expect_same_as_kotlinc_release(source, "LocalFunctionMixedCaptureCarrier");
}
