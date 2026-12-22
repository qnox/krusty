//! A `for` loop over an unsigned array inside an inlined `with` lambda keeps kotlinc's line and
//! local-variable tables.

use super::common;

const SRC: &str = include_str!("box_regressions/unsignedArrayLoopInWith.kt");

#[test]
fn an_unsigned_array_loop_in_with_matches_kotlinc_bytes() {
    // PLATFORM-SPECIFIC: compare the entire JVM classfile, including its line and local tables.
    let source =
        krusty::conformance::prepare_test_source(SRC, krusty::conformance::TestTarget::Jvm);
    let (declarations, _) = source
        .split_once("\nfun box")
        .expect("whole fixture has box");
    common::assert_classes_identical_to_kotlinc(
        "UnsignedArrayLoopInWith",
        declarations,
        &["UnsignedArrayLoopInWithKt"],
    );
}

#[test]
fn an_unsigned_array_loop_in_with_runs_like_kotlinc() {
    let source =
        krusty::conformance::prepare_test_source(SRC, krusty::conformance::TestTarget::Jvm);
    common::expect_box_same_as_kotlinc(&source, "unsigned_array_loop_in_with");
}
