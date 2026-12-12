//! When no later tower level accepts the call, the diagnostic list is kotlinc 2.4.21's: the same
//! records, in the same order, including the count.

use super::common;

/// The member extension is the only candidate, and its parameter does not accept the argument.
#[test]
fn inapplicable_member_extension_keeps_its_argument_mismatch() {
    const MAIN: &str = "object Utils {\n\
\x20   interface Session\n\
\x20   interface Scope\n\
\x20   fun Scope.search(session: Session): String = \"s\"\n\
\x20   fun Scope.go(x: String): String = search(x)\n\
}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", MAIN)], &[]);
    common::expect_identical_rejection(
        &result,
        "inapplicable member extension keeps its argument mismatch",
    );
}

/// The enclosing member runs, and the classes are kotlinc's.
#[test]
fn applicable_enclosing_member_matches_kotlinc_class_bytes() {
    let src = include_str!("box_regressions/memberOverInapplicableExtension.kt");
    common::assert_classes_identical_to_kotlinc(
        "memberOverInapplicableExtension",
        src,
        &[
            "MemberOverInapplicableExtensionKt",
            "Utils",
            "Utils$Updater",
            "Utils$Scope",
            "Utils$Session",
        ],
    );
}
