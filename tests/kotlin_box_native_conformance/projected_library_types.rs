//! Projection and omitted-default shapes preserved by the official KLIB producer.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library function passes `select as Sel<*>` to a generic constructor: the official producer
/// types the call `WithOwner<out Any?>` and the parameter takes the projected value.
#[test]
fn native_official_dependency_star_projected_cast_fits_a_generic_constructor_parameter() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/starProjectedCastConstructorArgument.kt"),
        "starProjectedCastConstructorArgument",
    );
}

#[test]
fn native_official_dependency_reads_out_projected_holder() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyReadsOutProjectedHolder.kt"),
        "DependencyReadsOutProjectedHolder",
    );
}

/// A library call of a generic member that a file-private class inherits from a public class.
#[test]
fn native_official_dependency_calls_a_generic_member_inherited_through_a_private_class_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsAGenericMemberInheritedThroughAPrivateClass.kt"
        ),
        "DependencyCallsAGenericMemberInheritedThroughAPrivateClass",
    );
}

/// A library function returns a bound reference to a member a file-private class inherits from a
/// public class: the reference stands for the inherited member.
#[test]
fn native_official_dependency_references_a_member_inherited_through_a_private_class() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyReferencesAMemberInheritedThroughAPrivateClass.kt"
        ),
        "DependencyReferencesAMemberInheritedThroughAPrivateClass",
    );
}

/// A library body passes a star-projected class value where its own unchecked cast named the
/// class with an argument.
#[test]
fn native_official_dependency_passes_a_star_projected_class() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyPassesStarProjectedClass.kt"),
        "DependencyBodyPassesStarProjectedClass",
    );
}

/// A library member calls through a star whose type parameter has several upper bounds.
#[test]
fn native_official_dependency_calls_through_a_star_of_intersection_bounds_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsThroughAStarOfIntersectionBounds.kt"
        ),
        "DependencyCallsThroughAStarOfIntersectionBounds",
    );
}

/// A library constructor initializes a property with an object literal whose member returns out of
/// an inline lambda.
#[test]
fn native_official_dependency_constructor_literal_returns_early_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyConstructorLiteralReturns.kt"),
        "DependencyConstructorLiteralReturns",
    );
}

#[test]
fn native_official_dependency_suspend_interface_member_omits_its_default() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/OmittedDefaultOfSuspendInterfaceMember.kt"),
        "OmittedDefaultOfSuspendInterfaceMember",
    );
}

/// A library call of a type-parameter result through a star-projected receiver.
#[test]
fn native_official_dependency_type_parameter_result_through_a_star_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsATypeParameterResultThroughAStar.kt"
        ),
        "DependencyCallsATypeParameterResultThroughAStar",
    );
}

/// A suspend inline block of a library returns from an inline loop around it.
#[test]
fn native_official_dependency_suspend_inline_block_returns_from_an_inline_loop() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencySuspendInlineBlockReturnsFromAnInlineLoop.kt"
        ),
        "DependencySuspendInlineBlockReturnsFromAnInlineLoop",
    );
}

/// A library body calls `Any`'s members on a `KClass`, which declares them itself.
#[test]
fn native_official_dependency_calls_any_members_on_a_kclass_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/LibraryCallsAnyMembersOnKClass.kt"),
        "LibraryCallsAnyMembersOnKClass",
    );
}

/// A program's suspend member of an inner class calls a library's inline member on a receiver
/// typed with the parameter of the generic class around it.
#[test]
fn native_official_dependency_inline_member_is_called_from_an_inner_class_of_a_generic_class() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyInlineMemberCalledFromAnInnerClassOfAGenericClass.kt"
        ),
        "DependencyInlineMemberCalledFromAnInnerClassOfAGenericClass",
    );
}

#[test]
fn native_official_dependency_suspend_abstract_class_member_omits_its_default() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/OmittedDefaultOfSuspendAbstractClassMember.kt"
        ),
        "OmittedDefaultOfSuspendAbstractClassMember",
    );
}

#[test]
fn native_official_dependency_abstract_class_member_omits_its_default() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/OmittedDefaultOfAbstractClassMember.kt"),
        "OmittedDefaultOfAbstractClassMember",
    );
}

#[test]
fn native_official_dependency_inline_writes_a_captured_variable_from_a_lambda() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyInlineWritesACapturedVariableFromALambda.kt"
        ),
        "DependencyInlineWritesACapturedVariableFromALambda",
    );
}

#[test]
fn native_official_dependency_inline_calls_a_function_beside_a_class_with_a_private_member() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyInlineCallsFunctionBesideClassWithPrivateMember.kt"
        ),
        "DependencyInlineCallsFunctionBesideClassWithPrivateMember",
    );
}
