//! A condition that decides a branch: `&&` and `||` go to the branch, not through a value.
//!
//! Common IR writes `a && b` as a `when` answering `b` or `false`, and records which operator it
//! was. Lowered as that `when`, the answer is merged into a boolean the branch then tests. Where
//! the condition only chooses between two blocks, each operand branches to them itself: the left
//! operand decides alone when it can, and the right one is asked in a block of its own.

use super::*;
use krusty::ir::IrShortCircuitKind;

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// End the current block by going to `taken` when `condition` holds and to `otherwise` when
    /// it does not.
    ///
    /// Answers whether the condition reaches either block. One that always leaves, such as a
    /// `return` in its place, branches to neither and leaves the position terminated. After
    /// `true` the caller continues in one of the two blocks.
    pub(super) fn branch_on(
        &mut self,
        condition: u32,
        taken: Block,
        otherwise: Block,
    ) -> Result<bool, Unsupported> {
        if let Some((first, second, kind)) = self.short_circuit_operands(condition) {
            let second_block = self.builder.create_block();
            let reached = match kind {
                IrShortCircuitKind::And => self.branch_on(first, second_block, otherwise)?,
                IrShortCircuitKind::Or => self.branch_on(first, taken, second_block)?,
            };
            if !reached {
                return Ok(false);
            }
            self.continue_in(second_block);
            // The first operand reached a block whether or not the second one leaves.
            self.branch_on(second, taken, otherwise)?;
            return Ok(true);
        }
        let value = self.coerce(condition, Ty::Boolean)?;
        if self.terminated {
            return Ok(false);
        }
        let Some(value) = value else {
            return Err("a condition of no value".into());
        };
        self.builder.ins().brif(value, taken, &[], otherwise, &[]);
        Ok(true)
    }

    /// The operands of a lowered `&&` or `||`, in evaluation order, and which of the two it is.
    fn short_circuit_operands(&self, expression: u32) -> Option<(u32, u32, IrShortCircuitKind)> {
        let kind = *self.file.ir.short_circuits.get(&expression)?;
        let IrExpr::When { branches, .. } = self.file.ir.expr(expression) else {
            return None;
        };
        let [(Some(first), first_result), (None, else_result)] = branches.as_slice() else {
            return None;
        };
        Some(match kind {
            IrShortCircuitKind::And => (*first, *first_result, kind),
            IrShortCircuitKind::Or => (*first, *else_result, kind),
        })
    }
}
