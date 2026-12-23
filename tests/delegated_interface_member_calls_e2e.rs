//! A class delegating an interface (`class Storage : MutableMap<String, Any?> by HashMap()`) is
//! built, and called, as kotlinc builds and calls it: the forwarders carry the interface's
//! applied signatures, and a call on the class binds to its own forwarder.

use super::common;

#[test]
fn a_delegated_map_and_its_calls_are_byte_identical_to_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "DelegatedMutableMapRemove.kt",
        include_str!("box_regressions/delegatedMutableMapRemove.kt"),
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
