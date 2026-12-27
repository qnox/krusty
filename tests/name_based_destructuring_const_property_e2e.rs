//! A name-based entry over a `const val` (`(val number) = Constants`) reads the constant exactly as
//! an ordinary member read does: the destructured value is evaluated once by the declaration and
//! the entry is the folded constant. The portable program runs on every backend through the shared
//! regression inventory; here the JVM classes are compared with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/destructuringNameBasedConstProperty.kt");

#[test]
fn name_based_destructuring_of_a_const_property_matches_kotlinc_and_runs() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "NameBasedConstDestructure"),
        "OK"
    );
    common::assert_classes_identical_to_kotlinc_jdk(
        "NameBasedConstDestructure",
        SOURCE,
        &[
            "Constants",
            "Holder",
            "Holder$Companion",
            "NameBasedConstDestructureKt",
        ],
    );
}
