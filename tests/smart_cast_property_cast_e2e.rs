//! A written cast reads a smart-cast property at its declared type: kotlinc materializes a smart
//! cast only where a consumer requires the narrowed type, and a cast operand requires none. So the
//! cast keeps its own null check and class check instead of unboxing the narrowed value first.

use super::common;

const SHARED: &str = include_str!("box_regressions/castOverSmartCastProperty.kt");

#[test]
fn written_casts_over_smart_cast_properties_match_kotlinc() {
    let source = SHARED.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::byte_diff_against_kotlinc_cp(
        "SmartCastPropertyCast",
        &source,
        "SmartCastPropertyCastKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("SmartCastPropertyCastKt differs from kotlinc: {diff}"));
}
