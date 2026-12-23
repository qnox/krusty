//! Differential bytecode checks for compile-time constant folding of mixed numeric comparisons,
//! template `null`, `String.plus`, and signed `floorDiv`/`mod`.

use super::common;

const CONST_EVAL_SOURCE: &str = include_str!("box_regressions/constEvalSignedAndStringBuiltins.kt");

#[test]
fn const_eval_signed_and_string_builtins_match_kotlinc_bytecode() {
    let report =
        common::classes_against_kotlinc_module(&[("ConstEvalBuiltins.kt", CONST_EVAL_SOURCE)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
