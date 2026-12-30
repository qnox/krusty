//! Bytecode parity against kotlinc for calls of members another file's class writes by interface
//! delegation, where the member's scalar result overrides a generic one: the call names the box.
//!
//! PLATFORM-SPECIFIC: the result a member call names is a JVM descriptor. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/DelegatedMembersOfAnotherFileAnswerNarrowerValues.kt");

#[test]
fn delegated_members_of_another_file_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(SOURCE);
    let declarations = common::program_file(&source, "declarations.kt");
    let main = common::program_file(&source, "main.kt");
    let classes = common::classes_against_kotlinc_module(&[
        ("declarations.kt", &declarations),
        ("main.kt", &main),
    ]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
