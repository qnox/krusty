//! A conditional branch that is a block of statements ending in a generic call's erased result.

use super::*;
use crate::ir_emit::operand_representation::ErasedResult;

impl Emitter<'_> {
    /// The value and slot of a branch `{ statements; erasedCall() }` whose consumer narrows the
    /// erased result: kotlinc casts the call's result once, to the type the conditional's consumer
    /// needs, not first to the call's own type. An empty block is the plain block-value case.
    pub(super) fn statement_block_erased_tail(&self, body: u32, target: Ty) -> Option<(u32, Ty)> {
        let IrExpr::Block {
            stmts,
            value: Some(tail),
        } = self.ir.expr(body)
        else {
            return None;
        };
        if stmts.is_empty() {
            return None;
        }
        let Some(ErasedResult::Coerced { slot, .. }) = self.erased_reference_result(*tail) else {
            return None;
        };
        (self.value_ty(body).unboxed_primitive().is_none()
            && !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&target))
            && self.consumer_narrows_erased_result(*tail, target))
        .then_some((*tail, slot))
    }

    /// Emit the block with its tail's erased result left in the call's slot.
    pub(super) fn emit_statement_block_erased_tail(
        &mut self,
        body: u32,
        tail: u32,
        code: &mut CodeBuilder,
    ) {
        let inserted = self.erased_results.insert(tail);
        self.emit_value(body, code);
        if inserted {
            self.erased_results.remove(&tail);
        }
    }
}
