//! Bytecode parity against kotlinc when compiler-synthesized shared-operand temporaries
//! (compound extension receivers and compound indexed/increment operands) fold away constant
//! initializers through lowering's constant evaluation rather than spilling locals.

use super::common;

const SOURCE: &str = include_str!("box_regressions/compoundAssignConstantOperands.kt");

#[test]
fn compound_assign_constant_operands_match_kotlinc_bytes_and_execute() {
    common::expect_box_ok_with_stdlib(SOURCE, "CompoundAssignConstantOperands");
    let classes =
        common::classes_against_kotlinc_module(&[("CompoundAssignConstantOperands.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
