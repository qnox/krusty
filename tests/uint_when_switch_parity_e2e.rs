//! `UInt` `when` subjects with constant arms dispatch through `tableswitch`/`lookupswitch` in
//! kotlinc, while `UByte`, `UShort`, `ULong`, and nullable `UInt?` do not.

use super::common;

#[test]
fn uint_when_switches_match_kotlinc_bytecode() {
    let classes = common::classes_against_kotlinc_module(&[(
        "UintWhenSwitch.kt",
        include_str!("box_regressions/uintWhenSwitch.kt"),
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
