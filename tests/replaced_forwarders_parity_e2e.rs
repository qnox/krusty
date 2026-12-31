//! Bytecode parity against kotlinc for a class that overrides what its superclass delegates, where
//! the superclass's member has a signature of its own.
//!
//! PLATFORM-SPECIFIC: which bridges the class then writes is a JVM fact. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/anOverrideReplacesAForwarderOfAnotherSignature.kt");

#[test]
fn overrides_of_delegated_members_match_kotlinc_bytes() {
    let cell = common::program_file(SOURCE, "cell.kt");
    let main = common::program_file(SOURCE, "main.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("cell.kt", &cell), ("main.kt", &main)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
