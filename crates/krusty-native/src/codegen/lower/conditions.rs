//! A condition that decides a branch: `&&` and `||` go to the branch, not through a value.
//!
//! Common IR writes `a && b` as a `when` answering `b` or `false`, and records which operator it
//! was. Lowered as that `when`, the answer is merged into a boolean the branch then tests. Where
//! the condition only chooses between two blocks, each operand branches to them itself: the left
//! operand decides alone when it can, and the right one is asked in a block of its own.

use super::*;
use krusty::ir::IrShortCircuitKind;

/// Which targets of `BodyLowering::branch_on` received an edge.
#[derive(Clone, Copy)]
pub(super) struct BranchReach {
    pub(super) on_true: bool,
    pub(super) on_false: bool,
}

impl BodyLowering<'_, '_, '_> {
    /// End the current block by going to `on_true` when `condition` holds and to `on_false` when
    /// it does not.
    ///
    /// The answer says which targets got an edge: an operand that leaves (`a || return`) ends the
    /// current block, yet the target an earlier operand already jumped to is still reached. A
    /// condition that always leaves reaches neither and leaves the position terminated.
    pub(super) fn branch_on(
        &mut self,
        condition: u32,
        on_true: Block,
        on_false: Block,
    ) -> Result<BranchReach, Unsupported> {
        if let Some((first, second, kind)) = self.file.ir.short_circuit_operands(condition) {
            let second_operand = self.builder.create_block();
            let first_reach = match kind {
                IrShortCircuitKind::And => self.branch_on(first, second_operand, on_false)?,
                IrShortCircuitKind::Or => self.branch_on(first, on_true, second_operand)?,
            };
            let (reaches_second, first_target) = match kind {
                IrShortCircuitKind::And => (first_reach.on_true, first_reach.on_false),
                IrShortCircuitKind::Or => (first_reach.on_false, first_reach.on_true),
            };
            let mut reach = if reaches_second {
                self.continue_in(second_operand);
                self.branch_on(second, on_true, on_false)?
            } else {
                BranchReach {
                    on_true: false,
                    on_false: false,
                }
            };
            match kind {
                IrShortCircuitKind::And => reach.on_false |= first_target,
                IrShortCircuitKind::Or => reach.on_true |= first_target,
            }
            return Ok(reach);
        }
        let value = self.coerce(condition, Ty::Boolean)?;
        if self.terminated {
            return Ok(BranchReach {
                on_true: false,
                on_false: false,
            });
        }
        let Some(value) = value else {
            return Err("a condition of no value".into());
        };
        self.builder.ins().brif(value, on_true, &[], on_false, &[]);
        Ok(BranchReach {
            on_true: true,
            on_false: true,
        })
    }

    /// A loop's test, emitted into the block the current position is in: go round again or leave.
    /// A condition that is never false takes no test at all, which is what keeps the exit of a
    /// `while (true)` out of the graph.
    pub(super) fn loop_test(
        &mut self,
        cond: u32,
        always: bool,
        body_block: Block,
        exit: Block,
    ) -> Result<(), Unsupported> {
        if always {
            self.builder.ins().jump(body_block, &[]);
            return Ok(());
        }
        self.branch_on(cond, body_block, exit)?;
        Ok(())
    }
}
