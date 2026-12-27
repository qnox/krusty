//! Unreachable zero-length debug locals inside an inlined body must not anchor onto a live
//! instruction such as a `catch` handler, where they would falsely dirty temporary stores and
//! prevent temporary-variable elimination (`pop` instead of `astore`).

use super::common;

const SOURCE: &str = include_str!("box_regressions/deadInlinedLocalTemporaryElimination.kt");

#[test]
fn dead_inlined_locals_do_not_block_temporary_elimination() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    for class in [
        "DeadInlinedLocalTemporaryEliminationKt",
        "Outcome",
        "Outcome$Companion",
        "Outcome$Failure",
        "Comp",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "DeadInlinedLocalTemporaryElimination",
            &source,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|error| panic!("{class}: {error}"));
    }
    common::expect_box_same_as_kotlinc(&source, "DeadInlinedLocalTemporaryElimination");
}
