//! PLATFORM-SPECIFIC: official Wasm KLIB production and the Wasm artifact runner exercise imports.
//! The complete portable Kotlin input remains in the shared multi-module corpus.

use super::*;
use krusty::backend::Backend;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

#[path = "wasm_dependency_value_construction.rs"]
mod value_construction;

#[path = "wasm_dependency_projected_class.rs"]
mod projected_class;

#[test]
fn wasm_official_dependency_constructor_roots_allocate_and_rebind() {
    let source =
        include_str!("box_regressions/multimodule/dependencyConstructorAllocationExports.kt");
    let modules =
        krusty::conformance::split_modules(source).expect("the entire shared two-module program");
    assert_eq!(
        modules[1].files.len(),
        2,
        "the later checked source must reuse the allocation export"
    );
    run_against_official_producer(source, "DependencyConstructorAllocation");
}

#[test]
fn wasm_official_dependency_nested_generic_inline_tries_leave_no_stray_value() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyBodyNestsGenericInlineTries.kt"),
        "NestedGenericInlineTries",
    );
}

#[test]
fn wasm_official_dependency_array_initializers_run_once_per_element() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyArrayInitialization.kt"),
        "DependencyArrayInitialization",
    );
}

/// A public final class's members are lowered from the official producer's bodies: the consumer
/// constructs it, calls its function and reads and writes its properties.
#[test]
fn wasm_official_dependency_class_members_lower_from_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyClassMembers.kt"),
        "DependencyClassMembers",
    );
}

/// A library function that tests a value against a file-private interface of its library and calls
/// that interface's member lowers from the official producer's body through the interface's
/// installed class.
#[test]
fn wasm_official_dependency_file_private_interface_dispatches_through_its_installed_class() {
    run_against_official_producer(
        include_str!(
            "box_regressions/multimodule/dependencyInstalledInterfaceTypeTestAndMemberCall.kt"
        ),
        "DependencyInstalledInterfaceTypeTestAndMemberCall",
    );
}

#[test]
fn wasm_official_dependency_reads_out_projected_holder() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReadsOutProjectedHolder.kt"),
        "DependencyReadsOutProjectedHolder",
    );
}

#[test]
fn wasm_official_dependency_star_projected_cast_fits_a_generic_constructor_parameter() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/starProjectedCastConstructorArgument.kt"),
        "StarProjectedCastConstructorArgument",
    );
}

#[test]
fn wasm_official_dependency_nested_classes_lower_from_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyNestedClasses.kt"),
        "DependencyNestedClasses",
    );
}

/// A final class's secondary constructors delegate to its primary one: each construction lowers
/// from the official producer's bodies, the delegated initialization first.
#[test]
fn wasm_official_dependency_secondary_constructors_delegate_to_the_primary() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencySecondaryConstructors.kt"),
        "DependencySecondaryConstructors",
    );
}

/// Secondary constructors that reach the primary one through another secondary constructor lower
/// from the official producer's bodies, each running its own body after the one it delegates to.
#[test]
fn wasm_official_dependency_secondary_constructors_delegate_through_each_other() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyChainedSecondaryConstructors.kt"),
        "DependencyChainedSecondaryConstructors",
    );
}

#[test]
fn wasm_official_file_private_secondary_constructors_use_their_own_delegations() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyPrivateSecondaryConstructors.kt"),
        "DependencyPrivateSecondaryConstructors",
    );
}

#[test]
fn wasm_official_file_private_class_of_secondary_constructors_only_is_initialized_by_one() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyPrivateSecondaryOnlyConstructors.kt"),
        "DependencyPrivateSecondaryOnlyConstructors",
    );
}

/// Generic classes, a generic superclass and a secondary constructor of a generic class lower
/// from the official producer's bodies.
#[test]
fn wasm_official_dependency_generic_classes_lower_from_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyGenericClasses.kt"),
        "DependencyGenericClasses",
    );
}

/// Library bodies with a generic private function call, a `super` call, a nested class reading
/// its outer class's private property, a generic private member and reordered named arguments
/// lower from the official producer's bodies.
#[test]
fn wasm_official_dependency_body_member_forms_lower_from_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyBodyMemberForms.kt"),
        "DependencyBodyMemberForms",
    );
}

/// A library body calls generic members of a generic class and of a class private to its
/// library, binding the member's own type parameters and its class's.
#[test]
fn wasm_official_dependency_generic_members_of_library_classes_bind_every_type_parameter() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyGenericMembersOfLibraryClasses.kt"),
        "DependencyGenericMembersOfLibraryClasses",
    );
}

/// The official producer serializes the default member-extension body. The caller must pass the
/// extension argument while dispatching on the instance, for both inherited and overridden slots.
#[test]
fn wasm_official_dependency_interface_member_extension_dispatches_on_its_receiver() {
    run_against_official_producer(
        include_str!("box_regressions/libraryInterfaceMemberExtensionDefaults.kt"),
        "InterfaceMemberExtensionDefaults",
    );
}

/// A library body calls a member an abstract class inherits from several interfaces without a
/// body; the most specific inherited declaration, by its typed result, is the one it calls.
#[test]
fn wasm_official_dependency_inherited_abstract_members_select_the_most_specific() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInheritedAbstractMembers.kt"),
        "DependencyInheritedAbstractMembers",
    );
}

/// The most specific inherited declaration is selected by subtyping its result: a covariant type
/// argument of an `out` classifier, and an invariant argument against a use-site projection.
#[test]
fn wasm_official_dependency_inherited_covariant_results_select_by_variance() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInheritedCovariantResults.kt"),
        "DependencyInheritedCovariantResults",
    );
}

/// A library body reads a property of a generic class of its library at a concrete type argument,
/// and the read's value has that type.
#[test]
fn wasm_official_dependency_generic_property_reads_have_the_applied_type() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyGenericPropertyReads.kt"),
        "DependencyGenericPropertyReads",
    );
}

/// A serialized interface setter and a checked property write use the same dispatch slot, which
/// the dependency's concrete override implements with its narrower property type.
#[test]
fn wasm_official_dependency_setter_and_property_write_use_the_same_slot() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyMutableInterfaceProperty.kt"),
        "DependencyMutableInterfaceProperty",
    );
}

/// A library body reads a generic extension property at the receiver's type argument.
#[test]
fn wasm_official_dependency_generic_extension_properties_bind_their_type_parameters() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyGenericExtensionProperties.kt"),
        "DependencyGenericExtensionProperties",
    );
}

/// A library body appends an `Any?` to a `StringBuilder` by its `toString()`.
#[test]
fn wasm_official_dependency_string_builder_appends_any_value() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyStringBuilderAppendAny.kt"),
        "DependencyStringBuilderAppendAny",
    );
}

/// A library body constructs a generic class through the secondary constructor it selected,
/// although the call's instantiated parameter types differ from the declared ones.
#[test]
fn wasm_official_dependency_generic_secondary_construction_runs_the_selected_constructor() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyGenericSecondaryConstruction.kt"),
        "DependencyGenericSecondaryConstruction",
    );
}

#[test]
fn wasm_official_dependency_inherited_member_keeps_a_private_supertype_argument() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyPrivateAppliedSupertype.kt"),
        "DependencyPrivateAppliedSupertype",
    );
}

/// An interface member a class reaches only through a supertype is implemented by the member
/// its superclass inherits, for public classes and for classes private to the library.
#[test]
fn wasm_official_dependency_inherited_members_implement_indirect_interfaces() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInheritedInterfaceImplementations.kt"),
        "DependencyInheritedInterfaceImplementations",
    );
}

/// A later checked source realizes a subclass of a library class an earlier one already realized
/// and exported: the subclass inherits the superclass's members from the earlier realization, as
/// its own interface implementations, instead of realizing the superclass again.
#[test]
fn wasm_official_dependency_subclasses_inherit_members_realized_by_an_earlier_source() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyCrossUnitInheritedMembers.kt"),
        "DependencyCrossUnitInheritedMembers",
    );
}

/// A later source calls a final member of a class an earlier source realized: the class keeps its
/// one owner and the member is emitted for the later source as a function of the receiver.
#[test]
fn wasm_official_dependency_calls_final_members_of_a_class_an_earlier_source_realized() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyCrossUnitFinalMembers.kt"),
        "DependencyCrossUnitFinalMembers",
    );
}

/// A library body reads an abstract accessor of a class an earlier source realized: the read
/// dispatches through that class's frozen declaration rather than declaring the accessor again.
#[test]
fn wasm_official_dependency_reads_abstract_accessors_of_a_class_an_earlier_source_realized() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyCrossUnitAbstractAccessor.kt"),
        "DependencyCrossUnitAbstractAccessor",
    );
}

/// A subclass implements a library interface member with the body it inherits from its
/// superclass, which does not declare the interface and which no body calls.
#[test]
fn wasm_official_dependency_subclasses_implement_interfaces_with_inherited_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInheritedSuperclassImplementation.kt"),
        "DependencyInheritedSuperclassImplementation",
    );
}

/// A public constructor that delegates to a library-private primary constructor lowers from the
/// official producer's bodies, though no provider publishes the private constructor to source.
#[test]
fn wasm_official_dependency_public_constructors_delegate_to_a_private_primary() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyPrivatePrimaryConstructor.kt"),
        "DependencyPrivatePrimaryConstructor",
    );
}

/// A library body that asserts a value of a nullable-bounded type parameter non-null (`item!!`)
/// types the assertion `T & Any`, and lowers from the official producer's bodies.
#[test]
fn wasm_official_dependency_definitely_non_null_assertions_lower_from_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyDefinitelyNonNullAssertion.kt"),
        "DependencyDefinitelyNonNullAssertion",
    );
}

/// Two files of the consumer each install a different file-private interface of the library:
/// their members take distinct module-wide numbers, so each call reaches its own member.
#[test]
fn wasm_official_dependency_interfaces_installed_by_two_files_keep_distinct_numbers() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInstalledInterfacesInTwoFiles.kt"),
        "DependencyInstalledInterfacesInTwoFiles",
    );
}

/// Both the private class and the distinct local SAM implement the same inherited diamond.
/// The original whole program also retains null, unrelated-object and evaluation-order checks.
#[test]
fn wasm_official_inherited_module_sam_members_reach_their_own_implementation() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/selectedDependencyInterfaceCasts.kt"),
        "SelectedDependencyInterfaceCasts",
    );
}

/// Kotlin/Wasm 2.0.0 reads a mutable loop variable directly under its null guard.
#[test]
fn wasm_legacy_dependency_checks_mutable_loop_guard_lifetimes() {
    let source = include_str!("fixtures/klib_legacy_mutable_loop_guard/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_mutable_loop_guard/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "mutableLoopGuard",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyMutableLoopGuard") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the mutable loop guard fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("mutableLoopGuard.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the mutable loop guard program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the mutable loop guard fixture directory");
}

/// A bound reference in a Kotlin/Wasm 2.0.0 archive can name an inherited member.
#[test]
fn wasm_dependency_binds_an_inherited_member_to_its_original_receiver() {
    let source = include_str!("fixtures/klib_inherited_bound_member/Main.kt");
    let producer = include_str!("fixtures/klib_inherited_bound_member/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "inheritedBound",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "inheritedBoundMember") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir().expect("allocate the bound member fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("inheritedBound.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the bound member reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the bound member fixture directory");
}

// PLATFORM-SPECIFIC: both Wasm compilers link the shared consumer against the old archive.
#[test]
fn wasm_legacy_dependency_expands_an_inherited_inline_member() {
    let program = include_str!("box_regressions/multimodule/dependencyInheritedInlineMember.kt");
    let modules = krusty::conformance::split_modules(program).expect("a two-module regression");
    let [producer, consumer] = modules.as_slice() else {
        panic!("one producer and one consumer");
    };
    let ([(_, producer)], [(_, main)]) = (producer.files.as_slice(), consumer.files.as_slice())
    else {
        panic!("one source in each module");
    };
    let source = &format!("{main}\nfun main() {{ println(box()) }}\n");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "inheritedInlineMember",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyInheritedInlineMember") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the inherited inline fixture directory");
    let entry = work.join("Main.kt");
    let library = work.join("inheritedInlineMember.klib");
    std::fs::write(&entry, source).expect("write the shared consumer");
    std::fs::write(&library, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program_with_libraries(
        backend.compilation_target(),
        &work,
        &[entry],
        &[],
        std::slice::from_ref(&library),
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the inherited inline reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the inherited inline fixture directory");
}

/// Kotlin/Wasm 2.0.0 writes ordinary member and extension iterator loops with unmarked calls.
#[test]
fn wasm_dependency_preserves_defined_iterator_loop_binding() {
    let producer = include_str!("fixtures/klib_defined_iterator_binding/Producer.kt");
    compare_archived_wasm_dependency(
        "definedIteratorLoop",
        producer,
        include_str!("fixtures/klib_defined_iterator_binding/Main.kt"),
        &crate::fixture_klib_support::wasm_js_klib(
            "2.0.0",
            "iteratorLoop",
            &[("Producer.kt", producer)],
        ),
    );
}

#[test]
fn wasm_legacy_dependency_splices_field_backed_shared_captures() {
    compare_shared_archived_wasm_dependency(
        "legacyInlineSharedField",
        include_str!("box_regressions/multimodule/dependencyKlibClosureSharedField.kt"),
    );
}

#[test]
fn wasm_legacy_dependency_resumes_field_backed_shared_captures() {
    compare_shared_archived_wasm_dependency(
        "legacySuspendInlineSharedField",
        include_str!("box_regressions/multimodule/dependencyKlibClosureSuspendSharedField.kt"),
    );
}

#[test]
fn wasm_legacy_dependency_retains_crossinline_capture_in_a_returned_closure() {
    compare_shared_archived_wasm_dependency(
        "escapingCrossinlineCapture",
        include_str!("box_regressions/multimodule/dependencyKlibClosureEscapingCrossinline.kt"),
    );
}

fn compare_shared_archived_wasm_dependency(name: &str, program: &str) {
    let modules = krusty::conformance::split_modules(program).expect("a two-module regression");
    let [producer, consumer] = modules.as_slice() else {
        panic!("one producer and one consumer");
    };
    let ([(_, producer)], [(_, consumer)]) = (producer.files.as_slice(), consumer.files.as_slice())
    else {
        panic!("one source in each module");
    };
    let main = format!("{consumer}\nfun main() {{ check(box() == \"OK\"); println(\"OK\") }}\n");
    let archive =
        crate::fixture_klib_support::wasm_js_klib("2.0.0", name, &[("Producer.kt", producer)]);
    compare_archived_wasm_dependency(name, producer, &main, &archive);
}

fn compare_archived_wasm_dependency(name: &str, producer: &str, source: &str, archive: &[u8]) {
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, name) {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the archived dependency fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join(format!("{name}.klib"));
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the archived dependency reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let run = crate::common::run_freshly_written(
        Command::new("node")
            .arg("--no-warnings")
            .arg(work.join("box.mjs")),
    )
    .expect("run the Wasm program with Node.js");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the archived dependency fixture directory");
}

#[test]
fn wasm_legacy_dependency_resumes_through_a_terminal_inline_statement() {
    let producer = include_str!("fixtures/klib_legacy_cps_statement_tail/Producer.kt");
    compare_archived_wasm_dependency(
        "legacyCpsStatementTail",
        producer,
        include_str!("fixtures/klib_legacy_cps_statement_tail/Main.kt"),
        &crate::fixture_klib_support::wasm_js_klib(
            "2.0.0",
            "cpsStatementTail",
            &[("Producer.kt", producer)],
        ),
    );
}

// PLATFORM-SPECIFIC: use the Kotlin/Wasm 2.0 producer's exact fake override signatures.
#[test]
fn wasm_legacy_dependency_publishes_all_lexical_function_override_slots() {
    run_against_legacy_lexical_override(
        include_str!("box_regressions/multimodule/dependencyLexicalFunctionOverrideClosure.kt"),
        "lexicalOverride",
    );
}

// PLATFORM-SPECIFIC: dispatch getters and functions through the old producer's exact override graph.
#[test]
fn wasm_legacy_dependency_keeps_lexical_property_implementation_identity() {
    run_against_legacy_lexical_override(
        include_str!("box_regressions/multimodule/dependencyLexicalOverridePaths.kt"),
        "lexicalOverridePaths",
    );
}

fn run_against_legacy_lexical_override(source: &str, name: &str) {
    let modules =
        krusty::conformance::split_modules(source).expect("the shared two-module program");
    let [producer, consumer] = modules.as_slice() else {
        panic!("one producer and one consumer");
    };
    let [(_, producer_source)] = producer.files.as_slice() else {
        panic!("the complete producer is in one file");
    };
    let [(_, main)] = consumer.files.as_slice() else {
        panic!("the complete consumer is in one file");
    };
    let source = format!("{main}\nfun main() {{ println(box()) }}\n");
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, name) {
        return;
    }
    let backend = lane
        .backend(&source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir().expect("allocate the lexical override directory");
    let consumer = work.join("Main.kt");
    let library = work.join(format!("{name}.klib"));
    std::fs::write(&consumer, &source).expect("write the shared consumer");
    // The Kotlin/Wasm 2.0.0 producer's exact fake override signatures: the archive is built by
    // that release, not by the harness's.
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        name,
        &[("Producer.kt", producer_source)],
    );
    std::fs::write(&library, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program_with_libraries(
        backend.compilation_target(),
        &work,
        &[consumer],
        &[],
        std::slice::from_ref(&library),
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the archived lexical override reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(&source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", &source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let run = crate::common::run_freshly_written(
        Command::new("node")
            .arg("--no-warnings")
            .arg(work.join("box.mjs")),
    )
    .expect("run the Wasm program with Node.js");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the lexical override directory");
}

/// A Kotlin/Wasm library whose manifest lists no `depends` edge to the library that declares the
/// signatures it references still links to that owner: kotlinc-wasm 2.5.0 compiled and ran this
/// program, `tests/fixtures/klib_whole_program_link/README.md` records how, and printed `OK`.
/// kotlinc cannot write the edge-less manifest, so the shared multimodule corpus cannot express
/// it. The Native counterpart is `tests/klib_whole_program_link_e2e.rs`.
#[test]
fn wasm_links_an_exact_owner_its_producer_manifest_does_not_list() {
    link_edgeless_fixture(
        crate::fixture_klib_support::wasm_whole_program_link(),
        include_str!("fixtures/klib_whole_program_link/Main.kt"),
        &["owner.klib", "caller.klib"],
    );
}

/// A serialized inherited member the caller references names `owner.ChildCounter`, which the
/// owner serializes without that member: the call links through the owner's declared supertype.
/// kotlinc-wasm 2.5.0 compiled and ran this program, and
/// `tests/fixtures/klib_whole_program_inheritance/README.md` records how.
#[test]
fn wasm_links_an_inherited_member_through_the_linked_owner_class() {
    link_edgeless_fixture(
        crate::fixture_klib_support::wasm_whole_program_inheritance(),
        include_str!("fixtures/klib_whole_program_inheritance/Main.kt"),
        &["owner.klib", "caller.klib"],
    );
}

/// Link `source` against the fixture archives `klibs` built from `archives`, whose callers list no
/// `depends` edge to their owner, and run it on Wasm JS.
fn link_edgeless_fixture(
    archives: std::collections::BTreeMap<String, Vec<u8>>,
    source: &str,
    klibs: &[&str],
) {
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "wholeProgramLink") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let fixtures = crate::fixture_klib_support::write_archives(&archives);
    let compilation_target = backend.compilation_target();
    let libraries = krusty_wasm::open_program_libraries(
        [KlibLibraryInput::platform_stdlib(
            krusty::toolchain::kotlin_stdlib_klib(compilation_target)
                .expect("the exact target stdlib"),
            KlibStdlibSemantics::Wasm,
        )],
        klibs
            .iter()
            .map(|klib| KlibLibraryInput::dependency(fixtures.join(klib))),
        krusty::kotlin_version::ReferenceProfile::of_release(
            krusty::kotlin_version::environment_release(),
        ),
    )
    .expect("the edge-less caller and its owner open as one program");
    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_program_consumer(libraries, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    let work = crate::common::scratch_dir().expect("allocate the whole-program fixture directory");
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let run = crate::common::run_freshly_written(
        Command::new("node")
            .arg("--no-warnings")
            .arg(work.join("box.mjs")),
    )
    .expect("run the Wasm program with Node.js");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), b"OK\n");
    std::fs::remove_dir_all(work).expect("remove the whole-program fixture directory");
}

/// Run the shared two-module program through the product producer, then compile its consumer
/// against the library the exact official Wasm compiler produces and run it, on every target.
fn run_against_official_producer(source: &str, name: &str) {
    run_against_official_producer_with(source, name, &[]);
}

/// The shared program's consumer against an official producer invoked with `producer_arguments`
/// beyond the module graph's own reference arguments.
fn run_against_official_producer_with(source: &str, name: &str, producer_arguments: &[&str]) {
    for target in WasmTarget::ALL {
        let prepared =
            krusty::conformance::prepare_test_source(source, WasmLane { target }.test_target());
        let source = prepared.as_str();
        let consumer =
            compile_against_official_producer_with(source, name, target, producer_arguments);
        assert!(
            consumer.diags.diags.is_empty(),
            "{:#?}",
            consumer.diags.diags
        );
        let outcome = consumer.lane.run_artifacts(
            &consumer.work,
            &format!("official{name}"),
            "import",
            source,
            box_lane::CompiledProgram {
                artifacts: consumer.artifacts,
                native_imports: Vec::new(),
            },
        );
        assert_eq!(outcome, Outcome::Pass);
        std::fs::remove_dir_all(consumer.work).unwrap();
    }
}

/// The consumer of the shared two-module program, compiled against the official producer's
/// library after the product producer's whole program passed on the same target.
struct OfficialConsumer {
    lane: WasmLane,
    work: std::path::PathBuf,
    diags: DiagSink,
    artifacts: Vec<krusty::compiler::Artifact>,
}

fn compile_against_official_producer_with(
    source: &str,
    name: &str,
    target: WasmTarget,
    producer_arguments: &[&str],
) -> OfficialConsumer {
    let modules =
        krusty::conformance::split_modules(source).expect("the entire shared two-module program");
    let units = krusty::conformance::module_units(&modules);
    let lane = WasmLane { target };
    assert!(focused_wasm_lane_available(
        &lane,
        &format!("official{name}")
    ));
    let work = crate::common::scratch_dir().expect("official dependency producer directory");
    assert_eq!(
        lane.compile_modules_and_run(&work, &format!("product{name}"), &units, source,),
        Outcome::Pass,
        "the product producer's program passes"
    );
    compile_consumer_against_official_producer(source, target, producer_arguments, work)
}

/// The consumer of the shared two-module program, compiled against the library the official
/// producer writes from its module, in the scratch directory `work`.
fn compile_consumer_against_official_producer(
    source: &str,
    target: WasmTarget,
    producer_arguments: &[&str],
    work: std::path::PathBuf,
) -> OfficialConsumer {
    let options = krusty::conformance::WasmCompilerOptions::from_source(source)
        .expect("the original module graph's compilation options");
    let modules =
        krusty::conformance::split_modules(source).expect("the entire shared two-module program");
    let [producer, consumer] = modules.as_slice() else {
        panic!("producer and consumer modules")
    };
    assert_eq!(consumer.deps, std::slice::from_ref(&producer.name));
    let [(producer_stem, producer_text)] = producer.files.as_slice() else {
        panic!("one complete producer")
    };
    let lane = WasmLane { target };
    let backend = lane
        .backend(source)
        .expect("the module graph's Wasm configuration");
    let compilation_target = backend.compilation_target();
    let producer_path = work.join(format!("{producer_stem}.kt"));
    std::fs::write(&producer_path, producer_text).unwrap();
    let reference_arguments = options
        .reference_arguments(compilation_target)
        .iter()
        .chain(producer_arguments)
        .map(|argument| (*argument).to_owned())
        .collect::<Vec<_>>();
    let (produced, library) = crate::reference_invocation_support::run_reference(
        compilation_target,
        &work,
        &[producer_path],
        &reference_arguments,
        false,
    )
    .expect("the exact Wasm reference compiler is provisioned");
    assert_eq!(produced.status, 0, "official producer: {}", produced.stderr);
    let stems = consumer
        .files
        .iter()
        .map(|(stem, _)| stem.clone())
        .collect::<Vec<_>>();
    let inputs = consumer
        .files
        .iter()
        .zip(&stems)
        .map(|((_, source), stem)| krusty::source::SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let (artifacts, diags) = emit_dependency_consumer(library, &inputs, &stems, &backend);
    OfficialConsumer {
        lane,
        work,
        diags,
        artifacts,
    }
}

fn emit_dependency_consumer(
    library: std::path::PathBuf,
    inputs: &[krusty::source::SourceInput<'_>],
    stems: &[String],
    backend: &WasmBackend,
) -> (Vec<krusty::compiler::Artifact>, DiagSink) {
    let compilation_target = backend.compilation_target();
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            krusty::toolchain::kotlin_stdlib_klib(compilation_target)
                .expect("the exact target stdlib"),
            KlibStdlibSemantics::Wasm,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("the actual official producer artifact and target stdlib");
    emit_program_consumer(libraries, inputs, stems, backend)
}

/// The consumer `inputs` analyzed and emitted against the already linked `libraries`.
fn emit_program_consumer(
    libraries: KlibLibraries,
    inputs: &[krusty::source::SourceInput<'_>],
    stems: &[String],
    backend: &WasmBackend,
) -> (Vec<krusty::compiler::Artifact>, DiagSink) {
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        inputs,
        krusty::frontend::PlatformProvider::new(
            backend.compilation_target(),
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::from_environment(), "box"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, stems, backend, &mut diags);
    (artifacts, diags)
}

/// A producer before Kotlin 2.4.20 serialized a suspend inline function's body without a prepared
/// copy, as `-Xklib-ir-inliner=disabled` still does: the consumer expands the calls from that body.
#[test]
fn wasm_official_dependency_suspend_inline_calls_expand_without_a_prepared_copy() {
    run_against_official_producer_with(
        include_str!("box_regressions/multimodule/dependencySuspendInlineWithoutPreparedCopy.kt"),
        "SuspendInlineWithoutPreparedCopy",
        &["-Xklib-ir-inliner=disabled"],
    );
}

/// An official producer's suspend functions run in the consumer: their continuation classes are
/// printable classes of the dependency, and their resume check calls the stdlib's
/// `throwOnFailure` the same unit emits.
#[test]
fn wasm_official_dependency_suspend_functions_suspend_and_resume() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencySuspendInlineWithoutPreparedCopy.kt"),
        "SuspendInlineWithPreparedCopy",
    );
}

/// Kotlin/Wasm 2.0.0 writes a classic constructor reference as an argument to `let`.
#[test]
fn wasm_legacy_dependency_invokes_an_exact_constructor_reference() {
    let source = include_str!("fixtures/klib_legacy_constructor_reference/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_constructor_reference/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "constructorReference",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyConstructorReference") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the constructor reference fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("constructorReference.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the constructor reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the constructor reference fixture directory");
}

/// Kotlin/Wasm 2.0.0 records the exact type arguments of a file-private reference.
#[test]
fn wasm_legacy_dependency_invokes_a_private_generic_reference() {
    let source = include_str!("fixtures/klib_legacy_private_generic_reference/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_private_generic_reference/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "privateGenericReference",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyPrivateGenericReference") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir()
        .expect("allocate the private generic reference fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("privateGenericReference.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the private generic reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the private generic reference fixture directory");
}

/// Kotlin/Wasm 2.0.0 writes a destructuring declaration as a composite with its own origin
/// (the first frontend, `-language-version 1.9`; the second flattens it); the library function
/// reads both variables after it. The library is produced from the fixture's
/// source with that compiler, so no archive is kept.
#[test]
fn wasm_legacy_dependency_lowers_a_destructuring_declaration_composite() {
    let source = include_str!("fixtures/klib_legacy_destructuring_composite/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_destructuring_composite/Producer.kt");
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyDestructuringComposite") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir().expect("allocate the destructuring fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    std::fs::write(&producer_path, producer).expect("write the destructuring producer");
    std::fs::write(&consumer_path, source).expect("write the destructuring consumer");
    let library_path = produce_kotlin_2_0_0_wasm_library(&work, &producer_path, "destructuring");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the destructuring program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the destructuring fixture directory");
}

/// A library function that references a member through a subtype of its declaring class without
/// binding a receiver (`Sub::label`, declared by `Base`) lowers from its body. The library is
/// produced from the fixture's source with the Kotlin 2.0.0 Wasm compiler, so no archive is kept.
#[test]
fn wasm_legacy_dependency_lowers_an_unbound_reference_through_a_subtype() {
    let source = include_str!("fixtures/klib_legacy_unbound_subtype_reference/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_unbound_subtype_reference/Producer.kt");
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyUnboundSubtypeReference") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir().expect("allocate the unbound reference directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    std::fs::write(&producer_path, producer).expect("write the unbound reference producer");
    std::fs::write(&consumer_path, source).expect("write the unbound reference consumer");
    let library_path = produce_kotlin_2_0_0_wasm_library(&work, &producer_path, "unboundReference");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the unbound reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the unbound reference directory");
}

/// The library `producer` compiles to under the Kotlin 2.0.0 Wasm JS compiler and standard
/// library, written to `<directory>/<name>.klib`.
fn produce_kotlin_2_0_0_wasm_library(
    directory: &std::path::Path,
    producer: &std::path::Path,
    name: &str,
) -> std::path::PathBuf {
    let stdlib = krusty::toolchain::ensure_maven_artifact(
        "org.jetbrains.kotlin",
        "kotlin-stdlib-wasm-js",
        "2.0.0",
        "klib",
    )
    .expect("provision the Kotlin/Wasm 2.0.0 standard library");
    let arguments = [
        "-language-version".to_owned(),
        "1.9".to_owned(),
        "-Xwasm".to_owned(),
        "-Xwasm-target=wasm-js".to_owned(),
        "-Xir-produce-klib-file".to_owned(),
        format!("-Xklib-relative-path-base={}", directory.display()),
        "-ir-output-name".to_owned(),
        name.to_owned(),
        "-ir-output-dir".to_owned(),
        directory.display().to_string(),
        "-libraries".to_owned(),
        stdlib.display().to_string(),
        producer.display().to_string(),
    ];
    let (code, output) = kotlinc_compile_wasm_for_release("2.0.0", &arguments)
        .expect("provision and run the Kotlin 2.0.0 Wasm compiler");
    assert_eq!(code, 0, "{output}");
    directory.join(format!("{name}.klib"))
}

/// Compile Kotlin/Wasm sources live with `release`'s compiler, which has one JS compiler for both
/// targets: for a library written by an earlier frontend than the reference one. The output is a
/// library, not a class dump, so nothing is replayed or recorded.
fn kotlinc_compile_wasm_for_release(release: &str, args: &[String]) -> Option<(i32, String)> {
    crate::common::kotlinc_server::kotlinc_compile_on(
        krusty::compilation_target::CompilationTarget::WasmJs,
        Some(&crate::common::kotlinc_server::compiler_jar_for_release(
            release,
        )?),
        args,
        None,
        None,
    )
}

/// An official producer that declares no package writes the root package as one empty segment;
/// the consumer still finds the bodies its calls select.
#[test]
fn wasm_official_root_package_dependency_declarations_run_their_bodies() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/rootPackageDependencyDeclarations.kt"),
        "RootPackageDependencyDeclarations",
    );
}

#[test]
fn wasm_official_dependency_anonymous_object_overrides_its_root_member() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyAnonymousObjectRootOverride.kt"),
        "DependencyAnonymousObjectRootOverride",
    );
}

/// An official producer's anonymous object inherits an interface default that only dispatch
/// reaches: the consumer declares the inherited body and implements the member with it.
#[test]
fn wasm_official_dependency_anonymous_object_runs_its_inherited_interface_default() {
    run_against_official_producer(
        include_str!("box_regressions/libraryAnonymousObjectInheritedDefault.kt"),
        "AnonymousObjectInheritedDefault",
    );
}

/// An official producer's object extends a sealed class and overrides an interface member: the
/// consumer names the declarations the override implements with the object.
#[test]
fn wasm_official_dependency_object_names_the_declarations_its_overrides_implement() {
    run_against_official_producer(
        include_str!("box_regressions/libraryObjectOverridesThroughSealedSuperclass.kt"),
        "ObjectOverridesThroughSealedSuperclass",
    );
}

/// An official producer's lambda calls an abstract member of its receiver's class before anything
/// constructs the class: the call dispatches to the private subclass's override.
#[test]
fn wasm_official_dependency_abstract_member_called_before_construction_dispatches() {
    run_against_official_producer(
        include_str!(
            "box_regressions/multimodule/dependencyAbstractMemberCalledBeforeConstruction.kt"
        ),
        "DependencyAbstractMemberCalledBeforeConstruction",
    );
}

/// Kotlin/Wasm 2.3.20 writes the data-class copy defaults as reads of the original instance.
#[test]
fn wasm_legacy_dependency_copy_defaults_read_the_original_instance() {
    let source = include_str!("fixtures/klib_copy_member_defaults/Main.kt");
    let producer = include_str!("fixtures/klib_copy_member_defaults/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.3.20",
        "copyDefaults",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "copyMemberDefaults") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the copy member defaults fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("copyDefaults.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.3.20 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the copy member defaults reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings").arg(work.join("box.mjs"));
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the copy member defaults fixture directory");
}

/// An official producer's lambda takes a value of a class private to the library's file: the
/// lambda's header names the class as the body that creates it does.
#[test]
fn wasm_official_dependency_lambda_over_file_private_class_runs() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyLambdaOverFilePrivateClass.kt"),
        "DependencyLambdaOverFilePrivateClass",
    );
}

/// An official producer's body reads and writes a property a class private to its file inherits:
/// the accessors link to the inherited property's.
#[test]
fn wasm_official_dependency_file_private_class_inherited_property_runs() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyFilePrivateClassInheritedProperty.kt"),
        "DependencyFilePrivateClassInheritedProperty",
    );
}

/// A library function ends in a `try` all of whose paths leave it.
#[test]
fn wasm_library_ends_in_a_try_whose_every_path_leaves_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyEndsInATryWhoseEveryPathLeaves.kt");
    let stem = "DependencyEndsInATryWhoseEveryPathLeaves";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body ending in a try on {}",
            target.name()
        );
    }
}

/// An official producer dispatches serialized calls to interface default property accessors,
/// including delegated receivers, overrides, direct interface-typed reads, and qualified `super`.
#[test]
fn wasm_official_dependency_interface_default_accessor_dispatches() {
    run_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInterfaceDefaultAccessor.kt"),
        "DependencyInterfaceDefaultAccessor",
    );
}

fn run_with_oracle_and_official_producer(source: &str, stem: &str) {
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    run_against_official_producer(source, stem);
}

/// An official producer's library class overrides a member of another class of the same library and
/// calls a final member of that base through `super`.
#[test]
fn wasm_official_dependency_library_class_calls_super_of_final_member() {
    run_with_oracle_and_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodySuperCallsMethodOfLibraryClass.kt"),
        "DependencyBodySuperCallsMethodOfLibraryClass",
    );
}

/// An official producer's library class overrides an open member of another class of the same
/// library and calls both that open member and a final member through `super`.
#[test]
fn wasm_official_dependency_library_class_calls_super_of_open_and_final_members() {
    run_with_oracle_and_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass.kt"
        ),
        "DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass",
    );
}

/// An official producer's library bodies call the members of the unsigned classes, which the
/// consumer's support unit emits from the stdlib's bodies.
#[test]
fn wasm_official_dependency_calls_unsigned_members() {
    run_against_official_producer_with(
        include_str!("box_regressions/multimodule/dependencyUnsignedMembers.kt"),
        "DependencyUnsignedMembers",
        &["-language-version", "2.2"],
    );
}

/// Kotlin/Wasm 2.0.0 writes negated range membership as a negation of positive membership.
#[test]
fn wasm_legacy_dependency_negates_a_positive_membership_call() {
    let source = include_str!("fixtures/klib_legacy_negated_membership/Main.kt");
    let producer = include_str!("fixtures/klib_legacy_negated_membership/Producer.kt");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.0.0",
        "membership",
        &[("Producer.kt", producer)],
    );
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacyNegatedMembership") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work = crate::common::scratch_dir().expect("allocate the membership fixture directory");
    let producer_path = work.join("Producer.kt");
    let consumer_path = work.join("Main.kt");
    let library_path = work.join("membership.klib");
    std::fs::write(&producer_path, producer).expect("write the reference producer");
    std::fs::write(&consumer_path, source).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        backend.compilation_target(),
        &work,
        &[producer_path, consumer_path],
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the membership reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let mut node = Command::new("node");
    node.arg("--no-warnings")
        .arg(work.join("box.mjs"))
        .current_dir(&work);
    let run = crate::reference_recording_support::run_program_bounded(node);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the membership fixture directory");
}

/// A library body calls an override and leaves out arguments an interface member declares.
#[test]
fn wasm_library_override_of_an_interface_member_takes_its_defaults() {
    let source = include_str!("box_regressions/multimodule/DependencyBodyCallsAnOverrideOfAnInterfaceMemberLeavingDefaults.kt");
    let stem = "DependencyBodyCallsAnOverrideOfAnInterfaceMemberLeavingDefaults";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body calling an override of an interface member on {}",
            target.name()
        );
    }
}

/// A library body adapts a function value's `invoke` reference to a `Unit`-returning function type.
#[test]
fn wasm_library_adapts_a_function_value_invoke() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyAdaptsAFunctionValueInvoke.kt");
    let stem = "DependencyBodyAdaptsAFunctionValueInvoke";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body adapting a function value's invoke on {}",
            target.name()
        );
    }
}

/// A library body leaves out arguments of an interface member with a body: the call dispatches, so an
/// override in the library or in the program wins over the interface's own body.
#[test]
fn wasm_library_body_omitting_defaults_of_a_bodied_interface_member_dispatches() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyCallsInterfaceMemberLeavingDefaults.kt"
    );
    let stem = "DependencyBodyCallsInterfaceMemberLeavingDefaults";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body omitting the defaults of an interface member on {}",
            target.name()
        );
    }
}

/// Kotlin/Wasm 2.3.20 retains safe-call wrappers around receivers already smart-cast to non-null.
/// The shared program's consumer runs against the archive that release wrote from its producer.
#[test]
fn wasm_legacy_dependency_safe_call_reads_smart_cast_snapshots() {
    let source = include_str!("box_regressions/multimodule/dependencySafeCallOnNonNullSnapshot.kt");
    let modules =
        krusty::conformance::split_modules(source).expect("the entire shared two-module program");
    let [producer, consumer] = modules.as_slice() else {
        panic!("producer and consumer modules")
    };
    assert_eq!(consumer.deps, std::slice::from_ref(&producer.name));
    let [(_, producer_source)] = producer.files.as_slice() else {
        panic!("the producer module is one file")
    };
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, "legacySafeCallSnapshot") {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the module graph's Wasm configuration");
    let work = crate::common::scratch_dir().expect("allocate the safe snapshot fixture directory");
    let library_path = work.join("smartCastSafe.klib");
    let archive = crate::fixture_klib_support::wasm_js_klib(
        "2.3.20",
        "smartCastSafe",
        &[("Producer.kt", producer_source)],
    );
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.3.20 archive");
    let stems = consumer
        .files
        .iter()
        .map(|(stem, _)| stem.clone())
        .collect::<Vec<_>>();
    let inputs = consumer
        .files
        .iter()
        .zip(&stems)
        .map(|((_, text), stem)| krusty::source::SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert!(diags.diags.is_empty(), "{:#?}", diags.diags);
    let outcome = lane.run_artifacts(
        &work,
        "legacySafeCallSnapshot",
        "import",
        source,
        box_lane::CompiledProgram {
            artifacts,
            native_imports: Vec::new(),
        },
    );
    assert_eq!(outcome, Outcome::Pass);
    std::fs::remove_dir_all(work).expect("remove the safe snapshot fixture directory");
}

/// A library call through a star whose type parameter has several upper bounds.
#[test]
fn wasm_library_calls_through_a_star_of_intersection_bounds_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyCallsThroughAStarOfIntersectionBounds.kt"
    );
    let stem = "DependencyCallsThroughAStarOfIntersectionBounds";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library call through a star of intersection bounds on {}",
            target.name()
        );
    }
}

/// A library function passes a reference to a suspend function as a suspend function value.
#[test]
fn wasm_library_references_a_suspend_function_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyReferencesASuspendFunction.kt");
    let stem = "DependencyReferencesASuspendFunction";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library reference to a suspend function on {}",
            target.name()
        );
    }
}

/// A library body reads a delegated property of a class private to its file.
#[test]
fn wasm_library_reads_a_file_private_class_delegated_property() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyReadsAFilePrivateClassDelegatedProperty.kt"
    );
    let stem = "DependencyBodyReadsAFilePrivateClassDelegatedProperty";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body reading a delegated property of a file-private class on {}",
            target.name()
        );
    }
}

/// A library body reads a file-private property that is delegated.
#[test]
fn wasm_library_reads_a_file_private_delegated_property() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyReadsAFilePrivateDelegatedProperty.kt"
    );
    let stem = "DependencyBodyReadsAFilePrivateDelegatedProperty";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body reading a file-private delegated property on {}",
            target.name()
        );
    }
}

/// A library body references a suspend member another library's class overrides.
#[test]
fn wasm_library_references_a_suspend_member_another_library_overrides() {
    let source = include_str!("box_regressions/multimodule/DependencyBodyReferencesASuspendMemberAnotherLibraryOverrides.kt");
    let stem = "DependencyBodyReferencesASuspendMemberAnotherLibraryOverrides";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body referencing a suspend member another library overrides on {}",
            target.name()
        );
    }
}

/// A library call of a generic member that a file-private class inherits from a public class.
#[test]
fn wasm_library_calls_a_generic_member_inherited_through_a_private_class_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyCallsAGenericMemberInheritedThroughAPrivateClass.kt"
    );
    let stem = "DependencyCallsAGenericMemberInheritedThroughAPrivateClass";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a generic member inherited through a private class on {}",
            target.name()
        );
    }
}

/// A library body converts a function-typed value to a suspend function type.
#[test]
fn wasm_library_dependency_body_converts_a_function_value_to_suspend_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyConvertsAFunctionValueToSuspend.kt"
    );
    let stem = "DependencyBodyConvertsAFunctionValueToSuspend";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "DependencyBodyConvertsAFunctionValueToSuspend on {}",
            target.name()
        );
    }
}

/// A library class without a primary constructor declares a vararg secondary constructor that
/// delegates to another of the class.
#[test]
fn wasm_library_class_with_vararg_secondary_constructor() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyClassWithVarargSecondaryConstructor.kt"
    );
    let stem = "DependencyClassWithVarargSecondaryConstructor";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library class with a vararg secondary constructor on {}",
            target.name()
        );
    }
}

/// A library suspend lambda ends in an inline call whose result is inferred as `Nothing`.
#[test]
fn wasm_library_lambda_ending_in_nothing_typed_use() {
    let source =
        include_str!("box_regressions/multimodule/DependencyLambdaEndingInNothingTypedUse.kt");
    let stem = "DependencyLambdaEndingInNothingTypedUse";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library suspend lambda ending in a Nothing-typed use on {}",
            target.name()
        );
    }
}

/// A library body declares a local suspend function that captures a variable and suspends.
#[test]
fn wasm_library_declares_a_local_suspend_function() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyDeclaresALocalSuspendFunction.kt");
    let stem = "DependencyBodyDeclaresALocalSuspendFunction";
    super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body declaring a local suspend function on {}",
            target.name()
        );
    }
}

/// An official producer's body hands a `var` its lambdas share to an inlined call, which the
/// consumer's expansion binds to a local of its own: that local is the same cell.
#[test]
fn wasm_official_dependency_inline_receiver_is_captured_variable() {
    run_against_official_producer_with(
        include_str!("box_regressions/multimodule/dependencyInlineReceiverIsCapturedVariable.kt"),
        "DependencyInlineReceiver",
        &["-language-version", "2.2"],
    );
}

/// A library function whose whole body is `js(…)` and that hands an object of an `external`
/// interface back to Kotlin, which then calls a method of it. The program is for a JavaScript host
/// only, so it is not a shared program, and krusty cannot compile the producer from source.
const JS_RETURNS_EXTERNAL_OBJECT: &str = r#"// TARGET_BACKEND: WASM_JS
// MODULE: lib
// FILE: Lib.kt
package fixture.jsreturn

external interface Counter : JsAny {
    fun twice(value: Int): Int
}

internal fun makeCounter(): Counter? = js("({ twice: (value) => value * 2 })")

internal fun missingCounter(): Counter? = js("null")

private fun hiddenCounter(): Counter? = js("({ twice: (value) => value + value + 1 })")

fun probe(): Int = makeCounter()!!.twice(21) + hiddenCounter()!!.twice(1) - 3

fun publicCounter(): Counter? = js("({ twice: (value) => value * 5 })")

fun absent(): Boolean = missingCounter() == null

// MODULE: main(lib)
// FILE: Main.kt
package fixture.jsreturn

fun box(): String {
    if (probe() != 42) return "fail: probe"
    if (!absent()) return "fail: absent"
    if (publicCounter() == null) return "fail: direct call"
    if (publicCounter()!!.twice(2) != 10) return "fail: member call"
    return "OK"
}
"#;

/// A library's top-level property initialized by `js(…)` to an object of a file-private `external`
/// interface, which a function of the library then calls a method on. The initializer runs in the
/// library file's initialization, which is a different lowering from a function body's `js(…)`.
const JS_PROPERTY_INITIALIZER: &str = r#"// TARGET_BACKEND: WASM_JS
// MODULE: lib
// FILE: Lib.kt
package fixture.jsproperty

private external interface Tripler : JsAny {
    fun twice(value: Int): Int
}

private val tripler: Tripler? = js("({ twice: (value) => value * 3 })")

fun tripled(): Int = tripler!!.twice(2)

// MODULE: main(lib)
// FILE: Main.kt
package fixture.jsproperty

fun box(): String {
    if (tripled() != 6) return "fail: initializer"
    return "OK"
}
"#;

fn run_js_program_against_official_producer(source: &str, stem: &str) {
    let target = WasmTarget::Js;
    let prepared =
        krusty::conformance::prepare_test_source(source, WasmLane { target }.test_target());
    let source = prepared.as_str();
    let work = crate::common::scratch_dir().expect("official dependency producer directory");
    let consumer = compile_consumer_against_official_producer(source, target, &[], work);
    assert!(
        consumer.diags.diags.is_empty(),
        "{:#?}",
        consumer.diags.diags
    );
    let outcome = consumer.lane.run_artifacts(
        &consumer.work,
        stem,
        "import",
        source,
        box_lane::CompiledProgram {
            artifacts: consumer.artifacts,
            native_imports: Vec::new(),
        },
    );
    assert_eq!(outcome, Outcome::Pass);
    std::fs::remove_dir_all(consumer.work).unwrap();
}

/// A `js(…)` function of an official producer's library returns an object of an `external`
/// interface, which a function of the library then calls a method on.
#[test]
fn wasm_official_dependency_js_function_returns_an_external_object() {
    run_js_program_against_official_producer(
        JS_RETURNS_EXTERNAL_OBJECT,
        "officialJsReturnsExternalObject",
    );
}

/// A `js(…)` property initializer of an official producer's library file runs with the file's
/// initialization, and the object it stores is called through a file-private `external` interface.
#[test]
fn wasm_official_dependency_js_property_initializer() {
    run_js_program_against_official_producer(
        JS_PROPERTY_INITIALIZER,
        "officialJsPropertyInitializer",
    );
}

/// A library file with a top-level initializer that has an effect, and a `js(…)` function of it
/// returning an object: kotlinc runs the file's initialization before any top-level function of
/// the file, a JavaScript-backed one included.
const JS_INIT_ORDER: &str = r#"// TARGET_BACKEND: WASM_JS
// MODULE: lib
// FILE: Lib.kt
package fixture.jsorder

external interface Counter : JsAny {
    fun twice(value: Int): Int
}

var events = ""

val marker: Int = run { events += "init"; 1 }

fun makeCounter(): Counter? = js("({ twice: (value) => value * 2 })")

fun seen(): String = events

// MODULE: main(lib)
// FILE: Main.kt
package fixture.jsorder

fun box(): String {
    makeCounter()
    return if (seen() == "init") "OK" else "fail: " + seen()
}
"#;

#[test]
fn wasm_official_dependency_js_function_runs_the_file_initializer() {
    run_js_program_against_official_producer(JS_INIT_ORDER, "officialJsInitOrder");
}
