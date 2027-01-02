//! A branch behind a `false` condition, or after a `true` one, is never written, and neither is a
//! class declared only there. Names still count the declarations that are not written.

use super::common;

const SOURCE: &str = include_str!("box_regressions/deadBranchClasses.kt");

#[test]
fn a_dead_branch_writes_no_class_like_kotlinc() {
    let sources = &[("Dead.kt", SOURCE)];
    let classes = common::classes_against_kotlinc_module(sources);
    assert_eq!(classes.differences(), Vec::<String>::new());
    let reference = common::kotlinc_box_files_result(sources, "dead.DeadKt");
    assert_eq!(reference, "OK", "kotlinc runs the fixture");
    let krusty =
        common::compile_and_run_files_with_stdlib(sources).expect("krusty runs the fixture");
    assert_eq!(krusty, reference);
}
