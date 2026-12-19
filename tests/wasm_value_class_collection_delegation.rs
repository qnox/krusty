use super::*;

#[test]
fn delegated_collections_and_nothing_overrides_dispatch_on_both_wasm_targets() {
    for (source, stem) in [
        (
            include_str!("box_regressions/nothingOverrideOfScalarMember.kt"),
            "nothingOverrideOfScalarMember",
        ),
        (
            include_str!("box_regressions/valueClassMapDelegation.kt"),
            "valueClassMapDelegation",
        ),
        (
            include_str!("box_regressions/genericClassListDelegation.kt"),
            "genericClassListDelegation",
        ),
    ] {
        super::super::box_reference_classes::checked_box(source, stem)
            .expect("the exact Kotlin compiler must run the collection delegation fixture");
        let prepared = krusty::conformance::prepare_test_source(
            source,
            krusty::conformance::TestTarget::WasmJs,
        );
        expect_wasm_box(&prepared, stem);
    }
}
