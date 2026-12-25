//! Projection shapes preserved by the official KLIB producer.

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

/// A library body passes a star-projected class value where its own unchecked cast named the
/// class with an argument.
#[test]
fn native_official_dependency_passes_a_star_projected_class() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyPassesStarProjectedClass.kt"),
        "DependencyBodyPassesStarProjectedClass",
    );
}

/// A library call of a function-typed result over a starred receiver.
#[test]
fn native_official_dependency_member_over_a_starred_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsAMemberOverAStarredReceiver.kt"
        ),
        "DependencyCallsAMemberOverAStarredReceiver",
    );
}
