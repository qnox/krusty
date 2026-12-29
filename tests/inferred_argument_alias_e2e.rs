//! Differential bytecode and `@Metadata` checks for typealias abbreviations carried from an
//! operand through type-argument inference into an inferred declaration's type.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inferredArgumentTypeAlias.kt");

#[test]
fn an_argument_alias_reaches_the_inferred_result() {
    let report =
        common::classes_against_kotlinc_module(&[("InferredArgumentTypeAlias.kt", SOURCE)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
