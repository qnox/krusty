//! Parameter guards over a type parameter: kotlinc writes none when any bound admits `null`.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/guardsOfTypeParametersWithNullableBounds.kt");

#[test]
fn parameter_guards_read_every_declared_bound() {
    common::byte_diff_against_kotlinc_cp(
        "TypeParameterBoundGuards",
        SOURCE,
        "TypeParameterBoundGuardsKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("TypeParameterBoundGuardsKt differs from kotlinc: {diff}"));
}
