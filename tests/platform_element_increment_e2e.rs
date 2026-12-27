//! `list[i]++` over a Java collection: kotlinc checks the value the postfix update keeps.

use super::common;

const SOURCE: &str = include_str!("box_regressions/incrementOfPlatformElement.kt");

#[test]
fn postfix_updates_check_the_kept_platform_value() {
    common::byte_diff_against_kotlinc_cp(
        "PlatformElementIncrement",
        SOURCE,
        "PlatformElementIncrementKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("PlatformElementIncrementKt differs from kotlinc: {diff}"));
}
