//! Bytecode parity against kotlinc for calls on a class of another file that has a builtin's
//! members.
//!
//! PLATFORM-SPECIFIC: the JVM has `CharSequence.get` and the conversions of `Number` under names
//! of their own (`charAt`, `intValue`). The program itself is the shared one, which runs on every
//! target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/renamedBuiltinMembersOfAnotherFile.kt");

#[test]
fn calls_of_renamed_builtin_members_across_files_match_kotlinc_bytes() {
    let parents = common::program_file(SOURCE, "parents.kt");
    let main = common::program_file(SOURCE, "main.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("parents.kt", &parents), ("main.kt", &main)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
