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

/// Two library functions expand an inline function whose lambda parameter takes its default.
#[test]
fn native_official_dependency_expands_a_default_lambda_twice_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyExpandsADefaultLambdaTwice.kt"),
        "DependencyBodyExpandsADefaultLambdaTwice",
    );
}
