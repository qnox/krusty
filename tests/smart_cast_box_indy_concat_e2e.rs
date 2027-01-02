//! Full-class byte identity against `kotlinc -jvm-target 11` for smart-cast primitives
//! passed to `invokedynamic` string concatenation without unboxing.

use super::common;

const SOURCE: &str = include_str!("box_regressions/SmartCastBoxPassedToIndyStringConcat.kt");

#[test]
fn smart_cast_box_indy_concat_matches_kotlinc_at_jvm_11() {
    for class in ["SmartCastBoxPassedToIndyStringConcatKt", "H"] {
        let compared = common::compare_with_kotlinc_plugin_jdk(
            "SmartCastBoxPassedToIndyStringConcat",
            SOURCE,
            class,
            "11",
            &[],
        )
        .expect("the reference kotlinc is provisioned");
        assert!(
            compared.krusty_bytes == compared.reference_bytes,
            "{class} differs from kotlinc at -jvm-target 11\n--- krusty ---\n{}\n--- kotlinc ---\n{}",
            compared.krusty,
            compared.reference
        );
    }
}
