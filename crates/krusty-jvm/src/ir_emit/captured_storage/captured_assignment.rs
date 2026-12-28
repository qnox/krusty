//! Assignment to a captured mutable local's shared-cell storage.
//!
//! This owns the operand spill, shared-cell store, and source-line restoration as one operation:
//! copied inline values can temporarily enter a nested source frame while the assignment itself
//! remains on the captured local's source line.

use super::super::*;

pub(in crate::ir_emit) fn emit(
    emitter: &mut Emitter<'_>,
    expression: ExprId,
    holder: ExprId,
    elem: Ty,
    value: ExprId,
    code: &mut CodeBuilder,
) {
    // Like a plain local assignment, a captured-local assignment starts on its own source line
    // before evaluating the storage receiver. This also lets a copied lambda map the receiver load
    // through its inline source frame.
    emitter.mark_expression_start(expression, code);
    let enters_nested_frame =
        debug_lines::enters_nested_copied_lambda_frame(emitter.ir, expression, value);

    // A value that cannot carry the operand stack (`msg = try {…} finally {}`) can't run with the
    // holder on it. Spill it first, as shared-cell declaration does. An `ObjectRef` stores the
    // reference without the variable-class coercion; peel that before the spill so the temporary
    // keeps the operand's class.
    let value = if ir_ty_to_jvm(&elem).is_reference() {
        emitter.object_cell_stored_reference(value)
    } else {
        value
    };
    if emitter.spills_operand_prefix(value)
        && emitter.contains_suspension_point(value)
        && emitter.emit_cell_across_inlined_invoke(holder, elem, value, code)
    {
        // The holder stays on the stack and is saved with the operands beneath the invoke.
    } else if emitter.spills_operand_prefix(value) && emitter.contains_suspension_point(value) {
        // A value holding a suspension point in the marked body of a `$$forInline` copy: kotlinc
        // evaluates the holder first and keeps it in a local across the call.
        let temps = emitter.spill_to_temps(&[holder, value], code);
        for &(slot, ty, _) in &temps {
            load(ty, slot, code);
        }
        emitter.release_operand_spills(&temps);
    } else if emitter.spills_operand_prefix(value) {
        let temps = emitter.spill_to_temps(&[value], code);
        emitter.emit_value(holder, code);
        for &(slot, ty, _) in &temps {
            load(ty, slot, code);
        }
        emitter.release_operand_spills(&temps);
    } else {
        emitter.emit_value(holder, code);
        emitter.emit_element_value(elem, value, code);
    }

    if emitter.ir.source_line(value).is_some() || enters_nested_frame {
        if let Some(statement_line) = emitter.ir.statement_line(expression) {
            emitter.mark_expression_line(expression, statement_line, code);
        }
    }

    let (class, descriptor) = ref_class(&elem);
    let field = emitter.cw.fieldref(class, "element", descriptor);
    code.putfield(field, slot_words(ir_ty_to_jvm(&elem)) as i32);
}
