//! A data class property or bounded type parameter typed with `T & Any` preserves non-null
//! bounds across resolution and lowers without a null branch or missing parameter assertion.

use super::common;

const SOURCE: &str = include_str!("box_regressions/dataClassDefinitelyNonNullBounds.kt");

#[test]
fn dnn_data_class_properties_and_bounds_match_kotlinc() {
    for class in [
        "Marker",
        "Action",
        "Mark",
        "Both",
        "DnnProperty",
        "DnnBound",
        "DnnExplicitBound",
        "DnnMultiBound",
        "NonNullFirst",
        "NonNullSecond",
        "NullableBoth",
        "DnnDataClassPropertyKt",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "DnnDataClassProperty",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("the reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc:\n{diff}"));
    }
}
