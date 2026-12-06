//! A regenerated anonymous object's suspend member keeps its declaration's erased parameter type
//! while its copied body reads that parameter at the substituted type.
//!
use super::expect_wasm_box;

const SOURCE: &str = include_str!("box_regressions/SuspendCopiedParameter.kt");

#[test]
fn a_copied_suspend_member_reads_its_erased_parameter_at_the_substituted_type() {
    crate::box_reference_classes::checked_box(SOURCE, "wasmSuspendCopiedParameter")
        .expect("kotlinc must run the copied suspend member program");
    expect_wasm_box(SOURCE, "wasmSuspendCopiedParameter");
}
