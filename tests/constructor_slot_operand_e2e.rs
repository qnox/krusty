//! Constructor arguments consume operands via `emit_slot_operand` just like ordinary calls,
//! preserving erased reference results, retained array elements, and boxed primitive wrappers for
//! `Object`/type-parameter constructor parameters without redundant `checkcast` or unbox/rebox.

use super::common;

#[test]
fn constructor_slot_operand_consumption_matches_kotlinc() {
    let source = include_str!("box_regressions/constructorErasedSlotOperand.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("ConstructorErasedSlotOperand.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "ConstructorErasedSlotOperand");
}
