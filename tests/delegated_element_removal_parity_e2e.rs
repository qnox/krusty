//! Bytecode parity against kotlinc for a class that overrides `removeAt` over a superclass
//! delegating the list.
//!
//! PLATFORM-SPECIFIC: the JVM reaches the member as `remove(int)`. The superclass has the final
//! one at its own result, so the class writes only the bridge at `Object`. The program itself is
//! the shared one, which runs on every target.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/anOverrideOfAnElementRemovalADelegatingParentHas.kt");

#[test]
fn overrides_of_a_delegated_element_removal_match_kotlinc_bytes() {
    let differences = common::classes_against_kotlinc_module(&[("main.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
