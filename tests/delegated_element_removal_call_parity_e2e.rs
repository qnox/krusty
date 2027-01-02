//! Bytecode parity against kotlinc for a `removeAt` call on a class that delegates the list.
//!
//! PLATFORM-SPECIFIC: the JVM reaches the member as `remove(int)`, whose result is an `Object`,
//! and not by the class's own `removeAt`. The program itself is the shared one, which runs on
//! every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/anElementRemovedFromADelegatingList.kt");

#[test]
fn an_element_removal_called_on_a_delegating_class_matches_kotlinc_bytes() {
    let differences = common::classes_against_kotlinc_module(&[("main.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
