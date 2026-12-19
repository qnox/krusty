//! A member extension whose type parameter has a recursive bound (`R : Comparable<R>`).
//!
//! Before a lambda argument is analyzed, its call's unsolved formal stands for its declared bound.
//! That bound names the formal itself, and binding `R` to `Comparable<R>` made every later
//! substitution grow the type by one level, forever: compiling the kotlin repository's
//! `MarkdownReportRenderer` never finished. kotlinc approximates the self-reference to a star
//! projection, `Comparable<*>`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aRecursivelyBoundedMemberExtensionRuns.kt");

#[test]
fn a_recursively_bounded_member_extension_compiles_as_kotlinc_does() {
    let classes = common::classes_against_kotlinc_module(&[("Report.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
