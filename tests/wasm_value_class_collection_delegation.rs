use super::*;

#[test]
fn value_classes_implementing_collections_dispatch_on_both_wasm_targets() {
    let source = include_str!("box_regressions/valueClassCollectionDelegation.kt");
    super::super::box_reference_classes::checked_box(source, "valueClassCollectionDelegation")
        .expect("the exact Kotlin compiler must run the value-class collection fixture");
    expect_wasm_box(source, "valueClassCollectionDelegation");
}
