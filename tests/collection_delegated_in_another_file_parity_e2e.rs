//! Bytecode parity against kotlinc for a class that overrides members of a dependency's interface
//! its superclass delegates, where the superclass stands in another file.
//!
//! PLATFORM-SPECIFIC: which bridges the class then writes is a JVM fact: the superclass already
//! has the final `size()` that calls `getSize()`. The program itself is the shared one, which runs
//! on every target.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/anOverrideOverACollectionDelegatedInAnotherFile.kt");

#[test]
fn overrides_of_delegated_dependency_members_match_kotlinc_bytes() {
    let parent = common::program_file(SOURCE, "parent.kt");
    let main = common::program_file(SOURCE, "main.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("parent.kt", &parent), ("main.kt", &main)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
