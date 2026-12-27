//! Projection and omitted-default shapes preserved by the official KLIB producer.

use super::run_native_against_official_producer;

/// A library body calls a member of a class private to its file: the call dispatches to the
/// override its subclass declares.
#[test]
fn native_official_dependency_dispatches_to_override_of_private_class() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyBodyDispatchesToOverrideOfPrivateClass.kt"
        ),
        "DependencyBodyDispatchesToOverrideOfPrivateClass",
    );
}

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

/// A library body passes a star-projected class value where its own unchecked cast named the
/// class with an argument.
#[test]
fn native_official_dependency_passes_a_star_projected_class() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyPassesStarProjectedClass.kt"),
        "DependencyBodyPassesStarProjectedClass",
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

/// A library call of a type-parameter result through a star-projected receiver.
#[test]
fn native_official_dependency_type_parameter_result_through_a_star_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsATypeParameterResultThroughAStar.kt"
        ),
        "DependencyCallsATypeParameterResultThroughAStar",
#[test]
fn native_official_dependency_suspend_interface_member_omits_its_default() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/OmittedDefaultOfSuspendInterfaceMember.kt"),
        "OmittedDefaultOfSuspendInterfaceMember",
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
