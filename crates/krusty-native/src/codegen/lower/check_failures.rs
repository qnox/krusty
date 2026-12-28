//! Where a failed check goes: one out-of-line block per failure and unwind target.
//!
//! A null receiver or an index outside its array raises its exception in the runtime and then goes
//! where an exception in flight goes. Every check of one kind under one `try`, or under none, ends
//! the same way, so a frame makes that ending once and each check branches to it. A check is then
//! a compare and a branch on the path that passes, and the frame holds one call per kind of
//! failure for the register allocator to keep values alive across, not one per check. The block
//! is cold: it is laid out after the frame's ordinary code and weighs little in spill decisions.

use super::*;

/// A check whose failure the runtime raises as an exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CheckFailure {
    /// A member access on `null`: `NullPointerException`.
    NullReceiver,
    /// An index outside its array, with the index and the array's length:
    /// `IndexOutOfBoundsException`.
    IndexOutOfBounds,
}

impl CheckFailure {
    /// The runtime function that raises it. It always leaves its exception pending.
    fn raiser(self) -> &'static str {
        match self {
            Self::NullReceiver => "kt_null_receiver",
            Self::IndexOutOfBounds => "kt_index_out_of_bounds",
        }
    }

    /// What the raiser is told about the failed check.
    fn parameters(self) -> &'static [Ty] {
        match self {
            Self::NullReceiver => &[],
            Self::IndexOutOfBounds => &[Ty::Int, Ty::Int],
        }
    }
}

/// The failure blocks one frame has made so far, by the failure and the block it unwinds to.
#[derive(Default)]
pub(super) struct CheckFailures {
    blocks: HashMap<(CheckFailure, Block), Block>,
}

impl CheckFailures {
    /// End the current block in a branch to `failure`'s block for `target` when `failed` is set,
    /// and to `proceed` otherwise. Answers that branch, and the failure block when this branch is
    /// the first to reach it, which the caller then fills; its parameters are the failure's.
    fn branch(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        failed: Value,
        failure: CheckFailure,
        arguments: &[Value],
        target: Block,
        proceed: Block,
    ) -> (Inst, Option<Block>) {
        let mut made = None;
        let block = *self.blocks.entry((failure, target)).or_insert_with(|| {
            let block = builder.create_block();
            builder.set_cold_block(block);
            for argument in arguments {
                let ty = builder.func.dfg.value_type(*argument);
                builder.append_block_param(block, ty);
            }
            made = Some(block);
            block
        });
        let arguments: Vec<_> = arguments.iter().copied().map(BlockArg::Value).collect();
        let branch = builder.ins().brif(failed, block, &arguments, proceed, &[]);
        (branch, made)
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Raise `failure` when `failed` is set, and carry on otherwise. Answers the branch that
    /// decides it and the block it carries on in, which only that branch reaches.
    pub(super) fn fail_if(
        &mut self,
        failed: Value,
        failure: CheckFailure,
        arguments: &[Value],
    ) -> Result<(Inst, Block), Unsupported> {
        let target = self.unwind_target();
        let proceed = self.builder.create_block();
        if let Some(opened) = self.window {
            // Raising needs the lock, and a window runs without it: this failure gets its own
            // block, which takes the lock back first.
            let block = self.builder.create_block();
            self.builder.set_cold_block(block);
            let branch = self.builder.ins().brif(failed, block, &[], proceed, &[]);
            self.builder.switch_to_block(block);
            self.builder.seal_block(block);
            let thread = self.window_thread(opened)?;
            self.runtime_call_unchecked("kt_window_close", &[Ty::Long], Ty::Unit, &[thread])?;
            let raiser = self
                .file
                .import(failure.raiser(), failure.parameters(), Ty::Unit)?;
            let raiser = self.func_ref(raiser);
            self.builder.ins().call(raiser, arguments);
            self.builder.ins().jump(target, &[]);
            self.continue_in(proceed);
            return Ok((branch, proceed));
        }
        let (branch, made) =
            self.check_failures
                .branch(self.builder, failed, failure, arguments, target, proceed);
        if let Some(block) = made {
            self.builder.switch_to_block(block);
            let arguments = self.builder.block_params(block).to_vec();
            let raiser = self
                .file
                .import(failure.raiser(), failure.parameters(), Ty::Unit)?;
            let raiser = self.func_ref(raiser);
            self.builder.ins().call(raiser, &arguments);
            // The raiser left its exception pending, so this is a jump and not the check after a
            // call, which would branch on the slot that call just set.
            self.builder.ins().jump(target, &[]);
        }
        self.continue_in(proceed);
        Ok((branch, proceed))
    }
}

#[cfg(test)]
mod tests {
    use cranelift_codegen::ir::{types, BlockArg, Function, InstBuilder};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::{CheckFailure, CheckFailures};

    /// Checks that fail the same way to the same place share one cold block; another failure or
    /// another unwind target has its own.
    #[test]
    fn checks_of_one_failure_and_target_share_one_cold_block() {
        let mut function = Function::new();
        let mut context = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(&mut function, &mut context);
        let entry = builder.create_block();
        let outer = builder.create_block();
        let handler = builder.create_block();
        builder.switch_to_block(entry);
        let failed = builder.ins().iconst(types::I8, 0);
        let index = builder.ins().iconst(types::I32, 1);
        let length = builder.ins().iconst(types::I32, 2);

        let mut failures = CheckFailures::default();
        let mut made = Vec::new();
        for (failure, arguments, target) in [
            (CheckFailure::NullReceiver, &[][..], outer),
            (CheckFailure::NullReceiver, &[][..], outer),
            (CheckFailure::IndexOutOfBounds, &[index, length][..], outer),
            (CheckFailure::IndexOutOfBounds, &[length, index][..], outer),
            (CheckFailure::NullReceiver, &[][..], handler),
        ] {
            let proceed = builder.create_block();
            made.push(
                failures
                    .branch(&mut builder, failed, failure, arguments, target, proceed)
                    .1,
            );
            builder.switch_to_block(proceed);
        }
        builder.ins().return_(&[]);

        let [Some(null), None, Some(bounds), None, Some(handled)] = made[..] else {
            panic!("which checks made a block: {made:?}");
        };
        assert_ne!(null, bounds);
        assert_ne!(null, handled);
        for block in [null, bounds, handled] {
            assert!(function.layout.is_cold(block), "{block}");
        }
        assert!(function.dfg.block_params(null).is_empty());
        let carried: Vec<_> = function
            .dfg
            .block_params(bounds)
            .iter()
            .map(|value| function.dfg.value_type(*value))
            .collect();
        assert_eq!(carried, [types::I32, types::I32]);

        // The second bounds check hands its own index and length to the shared block.
        let branches: Vec<_> = function
            .layout
            .blocks()
            .filter_map(|block| function.layout.last_inst(block))
            .filter_map(|inst| {
                let [then, _] = function.dfg.insts[inst]
                    .branch_destination(&function.dfg.jump_tables, &function.dfg.exception_tables)
                else {
                    return None;
                };
                (then.block(&function.dfg.value_lists) == bounds).then(|| {
                    then.args(&function.dfg.value_lists)
                        .collect::<Vec<BlockArg>>()
                })
            })
            .collect();
        assert_eq!(
            branches,
            [
                vec![BlockArg::Value(index), BlockArg::Value(length)],
                vec![BlockArg::Value(length), BlockArg::Value(index)],
            ]
        );
    }
}
