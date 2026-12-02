//! Runtime behavior of `CallableReferencesToContextual` property references: the bound context
//! values travel in the carrier's `boundContextArguments`, a field of the 2.5 JVM runtime library,
//! so the program runs against the stdlib of the newest 2.5 release the `kotlin-versions` manifest
//! lists and must give the result that kotlinc release's own build of it gives.

use crate::common;

// PLATFORM-SPECIFIC: this pins the JVM `boundContextArguments` carrier of compiled references,
// which exists only in the 2.5 JVM runtime library; a portable program cannot observe it.
fn release() -> String {
    krusty::kotlin_version::KotlinVersion::supported()
        .into_iter()
        .rev()
        .find(|version| (version.major, version.minor) >= (2, 5))
        .expect("the kotlin-versions manifest lists a 2.5 release")
        .to_string()
}

/// The program as the JVM runner compiles it: the portable `OPTIONAL_JVM_INLINE_ANNOTATION`
/// placeholder expanded, since both compilers here are handed the source directly.
fn jvm_program(source: &str) -> String {
    krusty::conformance::prepare_test_source(source, krusty::conformance::TestTarget::Jvm)
}

fn release_stdlib() -> std::path::PathBuf {
    let release = release();
    common::kotlinc_server::kotlinc_lib_for_release(&release)
        .unwrap_or_else(|| panic!("kotlinc {release}"))
        .join("kotlin-stdlib.jar")
}

/// Compile `source` with the manifest's 2.5 kotlinc and run its `box()` against that release's
/// stdlib.
fn kotlinc_release_box_result(source: &str) -> String {
    let work = common::scratch_dir().expect("cannot allocate reference-runtime fixture");
    let main = work.join("Main.kt");
    std::fs::write(&main, source).expect("write reference fixture");
    let output = work.join("out");
    let stdlib = release_stdlib();
    let mut args = vec![main.to_string_lossy().into_owned()];
    args.extend(["-d".to_string(), output.to_string_lossy().into_owned()]);
    args.extend(common::language_directives::kotlinc_args(source));
    args.extend(["-cp".to_string(), stdlib.to_string_lossy().into_owned()]);
    let release = release();
    let (code, diagnostics) = common::kotlinc_server::kotlinc_compile_for_release(&release, &args)
        .unwrap_or_else(|| panic!("kotlinc {release} compiler unavailable"));
    assert_eq!(
        code, 0,
        "kotlinc {release} rejected the fixture: {diagnostics}"
    );
    let result = common::run_box(&[], "MainKt", &[output, stdlib, common::jdk_modules()])
        .expect("run kotlinc-built box fixture");
    let _ = std::fs::remove_dir_all(work);
    result
}

fn expect_same_as_kotlinc_release(source: &str, stem: &str) {
    let source = &jvm_program(source);
    let reference = kotlinc_release_box_result(source);
    assert_eq!(
        reference,
        "OK",
        "{stem}: kotlinc {} fixture must succeed",
        release()
    );
    let jdk = common::jdk_modules();
    let krusty = common::expect_box_run(source, stem, &[release_stdlib()], Some(jdk.as_path()));
    assert_eq!(
        krusty, reference,
        "{stem}: krusty and kotlinc results differ"
    );
}

/// Top-level, member and extension properties, read-only and mutable, bound and unbound: krusty's
/// whole result equals the manifest's 2.5 kotlinc's, and both are `OK`.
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
    let source = &jvm_program(include_str!(
        "box_regressions/contextParameters/valueClassContextPropertyReferences.kt"
    ));
    let reference = kotlinc_release_box_result(source);
    assert_eq!(
        reference,
        "OK",
        "kotlinc {} fixture must succeed",
        release()
    );
    let jdk = common::jdk_modules();
    let krusty = common::expect_box_run(
        source,
        "ValueClassContextPropertyReferences",
        &[release_stdlib()],
        Some(jdk.as_path()),
    );
    assert_eq!(krusty, reference, "krusty and kotlinc results differ");
}

/// The accessor's name hashes its result as well when that is a value class, even one over a
/// scalar that stays boxed, and a value-class extension receiver follows the contexts: a nullable
/// result, a member of that type, and extension properties on a value class, read and written.
#[test]
fn value_class_context_property_results_and_receivers_follow_their_declarations() {
    let source = &jvm_program(include_str!(
        "box_regressions/contextParameters/valueClassContextPropertyReferenceResults.kt"
    ));
    let reference = kotlinc_release_box_result(source);
    assert_eq!(
        reference,
        "OK",
        "kotlinc {} fixture must succeed",
        release()
    );
    let jdk = common::jdk_modules();
    let krusty = common::expect_box_run(
        source,
        "ValueClassContextPropertyReferenceResults",
        &[release_stdlib()],
        Some(jdk.as_path()),
    );
    assert_eq!(krusty, reference, "krusty and kotlinc results differ");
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
