//! `W?` for a value class over `Any?` is the box, since the carrier's own null cannot tell it apart
//! from a null `W`. Passing such a `W?` where `Any?` is expected keeps the box. The coercion has
//! the carrier's type, which krusty took for a read of the class's property and unboxed, failing
//! on a null `W?`.

use super::common;

const SRC: &str = include_str!("box_regressions/aBoxedNullableValueClassPassedAsAnyRuns.kt");

#[test]
fn a_boxed_nullable_value_class_passed_as_any_keeps_its_box() {
    let built = common::compare_with_kotlinc_plugin(
        "NullableAnyCarrier",
        &common::portable_sources::for_jvm(SRC),
        "NullableAnyCarrierKt",
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let method = "public static final void keep-";
    let reference = common::method_instructions(&built.reference, method);
    assert!(!reference.is_empty(), "kotlinc writes {method}");
    assert_eq!(
        common::method_instructions(&built.krusty, method),
        reference
    );
}
