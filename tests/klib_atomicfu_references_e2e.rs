//! PLATFORM-SPECIFIC: the KLIB forms kotlinc-native serializes for an atomicfu library.
//!
//! The atomicfu compiler plugin rewrites an inline extension of an atomic into a helper that takes
//! a lambda returning a reference to the atomic's field, and every operation on the atomic in its
//! body into the Native field intrinsic on that lambda's result. A producer that inlines before it
//! serializes leaves each caller holding the helper's inlined body, in which the lambda's
//! invocation is a returnable block returning the property reference. One that does not (any
//! producer before Kotlin 2.4.20, or `-Xklib-ir-inliner=disabled`) leaves each caller calling the
//! helper, which its metadata does not publish, with the lambda; the intrinsic's receiver is the
//! lambda's invocation until the call is expanded. A reference atomic is an `Any?` field whose
//! reads reach the atomic's declared type without a cast, and a producer without rich callable
//! references in KLIBs references each field by a plain property reference.
//!
//! A producer that does not inline before it serializes also leaves a call of atomicfu's `loop`,
//! which never completes, at the end of a valued function's body that has no `return` there.
//!
//! A read of a nullable reference atomic asserted non-null is the `Any?` field read, cast to
//! `Any?`, as the operand of a `CHECK_NOT_NULL` whose type argument is the atomic's declared type.
//!
//! The programs are the shared `multimodule/atomicfuDependencyFields.kt`,
//! `multimodule/atomicfuDependencyLoop.kt` and `multimodule/atomicfuDependencyNotNull.kt` and `multimodule/atomicfuDependencyGenericReceiver.kt` and `multimodule/atomicfuDependencyArrayElementsAsTypeParameter.kt` regressions, which every lane runs from krusty's own
//! library. This leaf builds each library with kotlinc-native instead, under each producer
//! configuration, and runs the consumer against the bodies it serialized; the JVM oracle runs the
//! program against the atomicfu runtime first.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const TEMPLATE_CONSTANTS: &str =
    include_str!("box_regressions/multimodule/DependencyTemplateFoldsConstants.kt");
const DEFAULT_LAMBDA_TWICE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyExpandsADefaultLambdaTwice.kt");
const INIT_BLOCK: &str =
    include_str!("box_regressions/multimodule/DependencyObjectLiteralWithInitBlock.kt");
const NULLABLE_ASSERTION: &str =
    include_str!("box_regressions/multimodule/DependencyBodyAssertsNonNullIntoNullableProperty.kt");
const ANONYMOUS_SET: &str =
    include_str!("box_regressions/multimodule/DependencyReturnsSetOfAnonymousObject.kt");
const CONTINUATION_BOUND: &str =
    include_str!("box_regressions/multimodule/DependencyContinuationBoundOfAClassFormal.kt");
const LATEINIT_INITIALIZATION: &str =
    include_str!("box_regressions/multimodule/DependencyTestsLateinitInitialization.kt");
const WHEN_SUBJECT_PROOF: &str =
    include_str!("box_regressions/multimodule/DependencyWhenSubjectProvesNonNull.kt");
const CAPTURED_POSTFIX: &str =
    include_str!("box_regressions/multimodule/DependencyPostfixIncrementOfACapturedVar.kt");
const STAR_INTERSECTION: &str =
    include_str!("box_regressions/multimodule/DependencyCallsThroughAStarOfIntersectionBounds.kt");
const PRIVATE_BOUND: &str =
    include_str!("box_regressions/multimodule/DependencyInlineBoundOfAPrivateNestedClassifier.kt");
const FUNCTION_REFERENCE_NAME: &str =
    include_str!("box_regressions/multimodule/DependencyReadsNameOfFunctionReference.kt");
const SMART_CAST_FLOATING_POINT: &str =
    include_str!("box_regressions/multimodule/DependencyBodyComparesSmartCastFloatingPoint.kt");
const GENERIC_CONSTRUCTOR_REFERENCE: &str =
    include_str!("box_regressions/multimodule/DependencyReferencesGenericConstructor.kt");
const PRIVATE_SETUP: &str = include_str!(
    "box_regressions/multimodule/DependencyBuildsAnObjectLiteralThroughAPrivateSetup.kt"
);
const PRIVATE_CLASS_PARAMETER: &str = include_str!(
    "box_regressions/multimodule/DependencyConstructsPrivateClassTakingPrivateClass.kt"
);
const RANGE_VALUE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyReturnsARangeValue.kt");

const LITERAL_RETURNS: &str =
    include_str!("box_regressions/multimodule/DependencyConstructorLiteralReturns.kt");
const FIELDS: &str = include_str!("box_regressions/multimodule/atomicfuDependencyFields.kt");
const LOOP: &str = include_str!("box_regressions/multimodule/atomicfuDependencyLoop.kt");
const DELEGATED: &str =
    include_str!("box_regressions/multimodule/atomicfuDependencyDelegatedProperty.kt");
const CALLBACKS: &str =
    include_str!("box_regressions/multimodule/DependencyReadsStarProjectedCallbackList.kt");
const NESTED: &str = include_str!("box_regressions/multimodule/atomicfuDependencyNestedLambdas.kt");
const OUTER: &str = include_str!("box_regressions/multimodule/atomicfuDependencyOuterAtomic.kt");
const PRIVATE_CLASS_INLINE: &str =
    include_str!("box_regressions/multimodule/atomicfuDependencyPrivateClassInlineMember.kt");
const NOT_NULL: &str = include_str!("box_regressions/multimodule/atomicfuDependencyNotNull.kt");
const GENERIC_RECEIVER: &str =
    include_str!("box_regressions/multimodule/atomicfuDependencyGenericReceiver.kt");
const EXTENSION_REFERENCE: &str = include_str!(
    "box_regressions/multimodule/DependencyReferencesExtensionFunctionAsReflectiveType.kt"
);
const BOUND_ADAPTER: &str =
    include_str!("box_regressions/multimodule/DependencyBoundAdapterOverExtensionReceiver.kt");
const INLINE_HELPER: &str =
    include_str!("box_regressions/multimodule/atomicfuDependencyInlineHelperMovesForward.kt");
const ARRAY_ELEMENTS: &str =
    include_str!("box_regressions/multimodule/atomicfuDependencyArrayElementsAsTypeParameter.kt");

/// The program's library and consumer sources, by file stem.
fn modules(program: &str) -> [(String, String); 2] {
    let modules = krusty::conformance::split_modules(program).expect("a two-module program");
    let [library, consumer] = modules.as_slice() else {
        panic!("the program declares a library and its consumer");
    };
    let only = |module: &krusty::conformance::ModuleBlock| {
        let [file] = module.files.as_slice() else {
            panic!("module {} declares one file", module.name);
        };
        file.clone()
    };
    [only(library), only(consumer)]
}

#[test]
fn dependency_atomicfu_helpers_update_the_field_their_inlined_lambda_references() {
    atomicfu_consumer_runs(FIELDS, &[]);
}

#[test]
fn dependency_atomicfu_helper_calls_update_the_field_their_lambda_references() {
    atomicfu_consumer_runs(FIELDS, &["-Xklib-ir-inliner=disabled"]);
}

/// A producer that neither inlines before it serializes nor writes rich callable references, as
/// a Kotlin 2.2 producer made kotlinx-coroutines' published KLIBs, serializes each field
/// reference as a plain property reference.
#[test]
fn dependency_atomicfu_plain_property_references_update_their_field() {
    atomicfu_consumer_runs(
        FIELDS,
        &[
            "-Xklib-ir-inliner=disabled",
            "-XXLanguage:-IrRichCallableReferencesInKlibs",
        ],
    );
}

/// A library body reads the callback list of a star-projected generic holder and casts it to the
/// pipeline's own callback type, the library built by kotlinc-native like ktor's.
#[test]
fn a_dependency_reads_a_star_projected_callback_list() {
    unplugged_consumer_runs(CALLBACKS, &[]);
}

/// A library body builds an object literal with an `init` block, the library built by
/// kotlinc-native like ktor's utils.
#[test]
fn a_dependency_builds_an_object_literal_with_an_init_block() {
    atomicfu_consumer_runs(INIT_BLOCK, &[]);
}

/// A library body stores a `!!` read into a nullable property, which kotlinc types as the
/// property's nullable type, the library built by kotlinc-native like ktor's utils.
#[test]
fn a_dependency_stores_a_not_null_assertion_into_a_nullable_property() {
    atomicfu_consumer_runs(NULLABLE_ASSERTION, &[]);
}

#[test]
fn a_dependency_template_folds_constants_of_other_types() {
    atomicfu_consumer_runs(TEMPLATE_CONSTANTS, &[]);
}

/// A library body returns a range value, built by kotlinc-native like the rest of the dependency
/// programs.
#[test]
fn a_dependency_returns_a_range_value() {
    atomicfu_consumer_runs(RANGE_VALUE, &[]);
}

/// A library suspend member of a generic class bounded by an interface and its nested class.
#[test]
fn a_dependency_suspend_member_of_a_class_bounded_by_an_interface_runs() {
    atomicfu_consumer_runs(CONTINUATION_BOUND, &[]);
}

/// A library member tests a `lateinit` property of its class through `::property.isInitialized`,
/// which kotlinc compiles to a null check of the field; the reference is never a value.
#[test]
fn a_dependency_tests_whether_a_lateinit_property_is_initialized() {
    atomicfu_consumer_runs(LATEINIT_INITIALIZATION, &[]);
}

/// An older producer, or `-Xklib-ir-inliner=disabled`, serializes the `isInitialized` call with
/// its property reference, as ktor's KLIBs do; a current one has already lowered it to a field
/// read.
#[test]
fn a_dependency_tests_whether_a_lateinit_property_is_initialized_in_an_uninlined_producer() {
    atomicfu_consumer_runs(LATEINIT_INITIALIZATION, &["-Xklib-ir-inliner=disabled"]);
}

/// A library `when` over a nullable parameter proves it non-null in its `else` branch.
#[test]
fn a_dependency_when_subject_proves_a_parameter_non_null() {
    atomicfu_consumer_runs(WHEN_SUBJECT_PROOF, &[]);
}

/// A library lambda post-increments a variable it captures.
#[test]
fn a_dependency_post_increments_a_captured_variable() {
    atomicfu_consumer_runs(CAPTURED_POSTFIX, &["-Xklib-ir-inliner=disabled"]);
}

/// A library member calls through a star whose type parameter has several upper bounds.
#[test]
fn a_dependency_calls_through_a_star_of_intersection_bounds() {
    atomicfu_consumer_runs(STAR_INTERSECTION, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_calls_through_a_star_of_intersection_bounds() {
    atomicfu_consumer_runs(STAR_INTERSECTION, &["-Xklib-ir-inliner=disabled"]);
}

/// A library inline member bounded by a nested interface of a private sealed interface.
#[test]
fn a_dependency_inline_member_bounded_by_a_private_nested_interface_runs() {
    atomicfu_consumer_runs(PRIVATE_BOUND, &[]);
}

#[test]
fn a_dependency_returns_a_set_of_an_anonymous_object_as_its_supertype() {
    atomicfu_consumer_runs(ANONYMOUS_SET, &[]);
}

#[test]
fn a_dependency_expands_a_default_lambda_twice() {
    atomicfu_consumer_runs(DEFAULT_LAMBDA_TWICE, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined, as ktor's are.
#[test]
fn an_uninlined_dependency_expands_a_default_lambda_twice() {
    atomicfu_consumer_runs(DEFAULT_LAMBDA_TWICE, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_dependency_reads_the_name_of_a_function_reference() {
    atomicfu_consumer_runs(FUNCTION_REFERENCE_NAME, &[]);
}

#[test]
fn a_dependency_compares_a_smart_cast_floating_point_operand() {
    atomicfu_consumer_runs(SMART_CAST_FLOATING_POINT, &[]);
}

#[test]
fn a_dependency_references_a_generic_class_constructor() {
    atomicfu_consumer_runs(GENERIC_CONSTRUCTOR_REFERENCE, &[]);
}

#[test]
fn a_dependency_builds_an_object_literal_through_a_private_setup() {
    atomicfu_consumer_runs(PRIVATE_SETUP, &[]);
}

#[test]
fn a_dependency_constructs_a_private_class_taking_a_private_class() {
    atomicfu_consumer_runs(PRIVATE_CLASS_PARAMETER, &[]);
}

/// A property delegated to an atomic (`by atomic(...)`) passes itself to the atomic's accessors as
/// an unbound `KProperty`, which designates no field. The library is built without the plugin, as
/// ktor's is, and by kotlinc-native; krusty's own plugin lowers the same program as a shared
/// regression.
#[test]
fn a_dependency_property_delegated_to_an_atomic_runs() {
    unplugged_consumer_runs(DELEGATED, &[]);
}

#[test]
fn a_dependency_property_delegated_to_an_atomic_runs_in_an_uninlined_producer() {
    unplugged_consumer_runs(DELEGATED, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_dependency_constructor_literal_returns_early() {
    atomicfu_consumer_runs(LITERAL_RETURNS, &[]);
}

#[test]
fn a_dependency_body_ending_in_an_inlined_loop_runs() {
    atomicfu_consumer_runs(LOOP, &[]);
}

/// The serialized body of a valued function ends in the call of `loop`, whose expansion never
/// reaches the body's end.
#[test]
fn a_dependency_body_ending_in_a_call_of_loop_runs() {
    atomicfu_consumer_runs(LOOP, &["-Xklib-ir-inliner=disabled"]);
}

/// A lambda nested in the loop's lambda designates the same field its enclosing lambda does.
#[test]
fn a_dependency_lambda_nested_in_a_loop_lambda_updates_its_atomic() {
    atomicfu_consumer_runs(NESTED, &[]);
}

#[test]
fn a_dependency_lambda_nested_in_a_loop_lambda_call_updates_its_atomic() {
    atomicfu_consumer_runs(NESTED, &["-Xklib-ir-inliner=disabled"]);
}

/// An inline extension of an atomic passes the atomic to a second extension that loops over it.
#[test]
fn a_dependency_inline_helper_passes_its_atomic_to_a_looping_helper() {
    atomicfu_consumer_runs(INLINE_HELPER, &[]);
}

#[test]
fn a_dependency_inline_helper_call_passes_its_atomic_to_a_looping_helper() {
    atomicfu_consumer_runs(INLINE_HELPER, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_dependency_inline_helper_of_plain_property_references_passes_its_atomic() {
    atomicfu_consumer_runs(
        INLINE_HELPER,
        &[
            "-Xklib-ir-inliner=disabled",
            "-XXLanguage:-IrRichCallableReferencesInKlibs",
        ],
    );
}

/// An inner class designates a field of the class holding its instance.
#[test]
fn a_dependency_inner_class_updates_its_outer_instances_atomic() {
    atomicfu_consumer_runs(OUTER, &[]);
}

#[test]
fn a_dependency_inner_class_call_updates_its_outer_instances_atomic() {
    atomicfu_consumer_runs(OUTER, &["-Xklib-ir-inliner=disabled"]);
}

/// `CHECK_NOT_NULL<T0>(arg0: T0?): T0` keeps the atomic's declared type as its type argument
/// while its operand is the `Any?` field read atomicfu casts to `Any?`.
#[test]
fn a_dependency_asserts_its_reference_atomic_read_non_null() {
    atomicfu_consumer_runs(NOT_NULL, &[]);
}

#[test]
fn a_dependency_asserts_its_reference_atomic_read_non_null_in_a_lambda_it_passes() {
    atomicfu_consumer_runs(NOT_NULL, &["-Xklib-ir-inliner=disabled"]);
}

/// A private inline member of an open class is expanded at its calls, not dispatched.
#[test]
fn a_dependency_private_class_inline_member_updates_its_atomic() {
    atomicfu_consumer_runs(PRIVATE_CLASS_INLINE, &[]);
}

#[test]
fn a_dependency_private_class_inline_member_call_updates_its_atomic() {
    atomicfu_consumer_runs(PRIVATE_CLASS_INLINE, &["-Xklib-ir-inliner=disabled"]);
}

/// A member of a generic class is called on a reference atomic's read, which the field intrinsic
/// returns as `Any?` with no cast to the class.
#[test]
fn a_dependency_calls_a_generic_member_on_its_reference_atomic_read() {
    atomicfu_consumer_runs(GENERIC_RECEIVER, &[]);
}

#[test]
fn a_dependency_calls_a_generic_member_on_its_reference_atomic_read_in_an_uninlined_producer() {
    atomicfu_consumer_runs(GENERIC_RECEIVER, &["-Xklib-ir-inliner=disabled"]);
}

/// The elements of a generic class's atomic array are mapped to the class's own type parameter,
/// nullable: each read is the `Any?` the array's accessor returns where the lambda declares `T?`.
#[test]
fn a_dependency_maps_its_atomic_array_elements_to_its_nullable_type_parameter() {
    atomicfu_consumer_runs(ARRAY_ELEMENTS, &[]);
}

#[test]
fn a_dependency_maps_its_atomic_array_elements_to_its_nullable_type_parameter_in_an_uninlined_producer(
) {
    atomicfu_consumer_runs(ARRAY_ELEMENTS, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_dependency_maps_its_atomic_array_elements_to_its_nullable_type_parameter_in_a_plain_reference_producer(
) {
    atomicfu_consumer_runs(
        ARRAY_ELEMENTS,
        &[
            "-Xklib-ir-inliner=disabled",
            "-XXLanguage:-IrRichCallableReferencesInKlibs",
        ],
    );
}

/// A library returns, calls and takes an unbound reference to an extension function, typed as the
/// reflective function class marked `@ExtensionFunctionType`.
#[test]
fn a_dependency_lowers_an_unbound_reference_to_an_extension_function() {
    atomicfu_consumer_runs(EXTENSION_REFERENCE, &[]);
}

/// A bound reference adapted over an extension function's receiver is serialized by a producer
/// without rich callable references as an adapter that declares the bound value as its extension
/// receiver.
#[test]
fn a_dependency_adapts_a_bound_reference_over_an_extension_receiver() {
    atomicfu_consumer_runs(BOUND_ADAPTER, &[]);
}

#[test]
fn a_dependency_adapts_a_bound_reference_over_an_extension_receiver_in_an_uninlined_producer() {
    atomicfu_consumer_runs(BOUND_ADAPTER, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_dependency_adapts_a_bound_reference_over_an_extension_receiver_in_a_plain_reference_producer()
{
    atomicfu_consumer_runs(
        BOUND_ADAPTER,
        &[
            "-Xklib-ir-inliner=disabled",
            "-XXLanguage:-IrRichCallableReferencesInKlibs",
        ],
    );
}

/// Produce `program`'s atomicfu library with `producer_arguments`, then compile and run its
/// consumer against the library's serialized bodies on Native.
fn atomicfu_consumer_runs(program: &str, producer_arguments: &[&str]) {
    consumer_runs(program, producer_arguments, true);
}

/// [`atomicfu_consumer_runs`] for a library its producer builds without the atomicfu compiler
/// plugin, as a library that only depends on atomicfu's runtime does: its atomics stay
/// `AtomicRef` objects, and a delegated one keeps its accessor calls.
fn unplugged_consumer_runs(program: &str, producer_arguments: &[&str]) {
    consumer_runs(program, producer_arguments, false);
}

fn consumer_runs(program: &str, producer_arguments: &[&str], plugin_applied: bool) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let [(library_stem, library), (consumer_stem, consumer)] = modules(program);
    let (library_file, consumer_file) =
        (format!("{library_stem}.kt"), format!("{consumer_stem}.kt"));
    let runtime =
        krusty::toolchain::atomicfu_runtime_jar().expect("the atomicfu runtime is provisioned");
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[
                (library_file.as_str(), library.as_str()),
                (consumer_file.as_str(), consumer.as_str()),
            ],
            "MainKt",
            &[runtime],
        ),
        "OK",
        "unexpected kotlinc result"
    );

    let plugin = krusty::toolchain::atomicfu_compiler_plugin_jar()
        .expect("the atomicfu compiler plugin is provisioned");
    let atomicfu =
        krusty::toolchain::atomicfu_klib(krusty::compilation_target::CompilationTarget::Native)
            .unwrap_or_else(|reason| panic!("{reason}"))
            .expect("Native has an atomicfu runtime KLIB");
    let work = common::scratch_dir().expect("allocate atomicfu producer directory");
    let source = work.join(&library_file);
    std::fs::write(&source, &library).unwrap();
    let library = work.join("counter");
    let mut producer = std::process::Command::new(root.join("bin/kotlinc-native"));
    if plugin_applied {
        producer.arg(format!("-Xplugin={}", plugin.display()));
    }
    let output = producer
        .arg("-l")
        .arg(&atomicfu)
        .args(producer_arguments)
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run exact Native KLIB producer");
    assert!(
        output.status.success(),
        "producer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(atomicfu),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the atomicfu dependency declarations");
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(&consumer).with_file_stem(&consumer_stem)],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::new(), "consumer"),
        &mut diags,
    );
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts = krusty::compiler::emit_analyzed(
        analysis,
        std::slice::from_ref(&consumer_stem),
        &backend,
        &mut diags,
    );
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let objects = artifacts
        .into_iter()
        .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(&image, "AtomicfuConsumer", &[], &[])
        .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME)
    );
    assert_eq!(output.stderr, Vec::<u8>::new());
    std::fs::remove_dir_all(work).unwrap();
}

const TRY_EVERY_PATH_LEAVES: &str =
    include_str!("box_regressions/multimodule/DependencyEndsInATryWhoseEveryPathLeaves.kt");

/// A library function ends in a `try` all of whose paths leave it.
#[test]
fn a_dependency_ends_in_a_try_whose_every_path_leaves() {
    atomicfu_consumer_runs(TRY_EVERY_PATH_LEAVES, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_ends_in_a_try_whose_every_path_leaves() {
    atomicfu_consumer_runs(TRY_EVERY_PATH_LEAVES, &["-Xklib-ir-inliner=disabled"]);
}

const SUSPEND_REFERENCE: &str =
    include_str!("box_regressions/multimodule/DependencyReferencesASuspendFunction.kt");

/// A library function passes a reference to a suspend function as a suspend function value.
#[test]
fn a_dependency_references_a_suspend_function() {
    atomicfu_consumer_runs(SUSPEND_REFERENCE, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_references_a_suspend_function() {
    atomicfu_consumer_runs(SUSPEND_REFERENCE, &["-Xklib-ir-inliner=disabled"]);
}

const OVERRIDE_OF_INTERFACE_MEMBER_DEFAULTS: &str =
    include_str!("box_regressions/multimodule/DependencyBodyCallsAnOverrideOfAnInterfaceMemberLeavingDefaults.kt");

/// A library body calls an override and leaves out arguments an interface member declares.
#[test]
fn a_dependency_body_calls_an_override_of_an_interface_member_leaving_defaults() {
    atomicfu_consumer_runs(OVERRIDE_OF_INTERFACE_MEMBER_DEFAULTS, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_body_calls_an_override_of_an_interface_member_leaving_defaults() {
    atomicfu_consumer_runs(
        OVERRIDE_OF_INTERFACE_MEMBER_DEFAULTS,
        &["-Xklib-ir-inliner=disabled"],
    );
}

const PRIVATE_INTERFACE_MEMBER: &str = include_str!(
    "box_regressions/multimodule/DependencyOverrideOfAPrivateNestedInterfaceMember.kt"
);
/// A library class implements a member of a class-private interface that an inline member calls.
#[test]
fn a_dependency_overrides_a_member_of_a_private_nested_interface() {
    atomicfu_consumer_runs(PRIVATE_INTERFACE_MEMBER, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_overrides_a_member_of_a_private_nested_interface() {
    atomicfu_consumer_runs(PRIVATE_INTERFACE_MEMBER, &["-Xklib-ir-inliner=disabled"]);
}

const PRIVATE_DEFAULT: &str =
    include_str!("box_regressions/multimodule/DependencyPrivateNestedInterfaceDefaultBody.kt");
/// A library calls a default body of an interface private to its enclosing class.
#[test]
fn a_dependency_calls_a_default_body_of_a_private_nested_interface() {
    atomicfu_consumer_runs(PRIVATE_DEFAULT, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_calls_a_default_body_of_a_private_nested_interface() {
    atomicfu_consumer_runs(PRIVATE_DEFAULT, &["-Xklib-ir-inliner=disabled"]);
}

const PRIVATE_CONSTRUCTOR_REFERENCE: &str = include_str!(
    "box_regressions/multimodule/DependencyReferencesAPrivateNestedClassConstructor.kt"
);
/// A library member references the constructor of a class private to its enclosing class.
#[test]
fn a_dependency_references_a_private_nested_class_constructor() {
    atomicfu_consumer_runs(PRIVATE_CONSTRUCTOR_REFERENCE, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_references_a_private_nested_class_constructor() {
    atomicfu_consumer_runs(
        PRIVATE_CONSTRUCTOR_REFERENCE,
        &["-Xklib-ir-inliner=disabled"],
    );
}

const GENERIC_INHERITED_THROUGH_PRIVATE: &str = include_str!(
    "box_regressions/multimodule/DependencyCallsAGenericMemberInheritedThroughAPrivateClass.kt"
);

/// A library call of a generic member that a file-private class inherits from a public class.
#[test]
fn a_dependency_calls_a_generic_member_inherited_through_a_private_class() {
    atomicfu_consumer_runs(GENERIC_INHERITED_THROUGH_PRIVATE, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_calls_a_generic_member_inherited_through_a_private_class() {
    atomicfu_consumer_runs(
        GENERIC_INHERITED_THROUGH_PRIVATE,
        &["-Xklib-ir-inliner=disabled"],
    );
}

const LITERAL_OBJECT: &str =
    include_str!("box_regressions/multimodule/DependencyConstructorLiteralReadsObject.kt");

/// A library constructor initializes a property with an object literal whose member reads a
/// library object, the library built by kotlinc-native like ktor's pipeline.
#[test]
fn a_dependency_constructor_literal_reads_a_library_object() {
    atomicfu_consumer_runs(LITERAL_OBJECT, &[]);
}

const LOCAL_SUSPEND_FUNCTION: &str =
    include_str!("box_regressions/multimodule/DependencyBodyDeclaresALocalSuspendFunction.kt");

/// A library body declares a local suspend function that captures a variable and suspends.
#[test]
fn a_dependency_body_declares_a_local_suspend_function() {
    atomicfu_consumer_runs(LOCAL_SUSPEND_FUNCTION, &[]);
}

/// The same, from a producer whose inline functions are kept uninlined.
#[test]
fn an_uninlined_dependency_body_declares_a_local_suspend_function() {
    atomicfu_consumer_runs(LOCAL_SUSPEND_FUNCTION, &["-Xklib-ir-inliner=disabled"]);
}
