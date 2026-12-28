//! Differential bytecode and `@Metadata` checks for typealias abbreviations carried from a value
//! parameter's declared type into an inferred declaration's type.

use super::common;

const SOURCE: &str = include_str!("box_regressions/declaredParameterTypeAlias.kt");

#[test]
fn a_parameter_alias_reaches_the_inferred_result() {
    let report =
        common::classes_against_kotlinc_module(&[("DeclaredParameterTypeAlias.kt", SOURCE)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
