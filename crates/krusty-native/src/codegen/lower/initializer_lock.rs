//! One guard for every initializer that publishes state before it has finished building it.
//!
//! A singleton's slot, a file's flag, a class's statics and an enum's entries are all set before
//! the code that fills them has run, so that a recursive read from the same thread finds the
//! initialization under way. Another thread that reads one of them in that window would see an
//! object or a property that is not built yet. A thread inside such an initializer is named to
//! the runtime by the address of the state it publishes (`kt_initializer_enter`, until
//! `kt_initializer_leave`, on the way out by an exception as well as by a return), and does not
//! yield the mutator lock at a poll. A foreign call in it does release the lock, since the call may
//! wait for another thread; a thread that then reads the published state while it is away waits for
//! the initializer to end (`kt_initializer_wait`), as in Kotlin/Native, where only the threads that
//! touch the same declaration wait. Reads that find the state built pay one load of
//! `kt_blocked_inits`, which is not zero only while a thread is away from an initializer.
//!
//! Under `-Xnative-parallel` a thread may read the state in an unlocked window, where another can
//! be doing the same, so one that finds the initializer not run takes the lock back and reads the
//! state again before it publishes anything ([`BodyLowering::run_locked`]). It gives the lock up
//! again when it is done. While a thread is inside an initializer the runtime counts it in
//! `kt_blocked_inits` there, so a thread in a window waits for it instead of reading on.

use super::*;

/// Where a read of an initializer's state comes back to, and whether the thread left a window to
/// run the initializer.
#[derive(Clone, Copy)]
pub(super) struct Retry {
    block: Block,
    left_window: cranelift_codegen::ir::StackSlot,
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Run `initialize` as an initializer no other thread can interleave with.
    pub(super) fn initializing_under_the_lock(
        &mut self,
        key: Value,
        initialize: &mut dyn FnMut(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        // The record of this initializer lives in the frame of the function that runs it, so the
        // depth of nesting is bounded by the stack and by nothing else.
        let record = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            16,
            3,
        ));
        let record = self.builder.ins().stack_addr(types::I64, record, 0);
        self.runtime_call_unchecked(
            "kt_initializer_enter",
            &[any(), any()],
            Ty::Unit,
            &[key, record],
        )?;
        self.undone_on_failure(initialize, &mut |body| {
            body.runtime_call_unchecked("kt_initializer_leave", &[], Ty::Unit, &[])
                .map(drop)
        })?;
        self.runtime_call_unchecked("kt_initializer_leave", &[], Ty::Unit, &[])
            .map(drop)
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Branch to `construct` when the state says the initializer has not run, else settle: wait
    /// for the initializer under `key`, a per-thread one has none, and go on to `done`.
    pub(super) fn construct_or_settle(
        &mut self,
        can_construct: Value,
        construct: Block,
        key: Option<Value>,
        done: Block,
        retry: Retry,
    ) -> Result<(), Unsupported> {
        let settled = self.builder.create_block();
        self.builder
            .ins()
            .brif(can_construct, construct, &[], settled, &[]);
        self.continue_in(settled);
        match key {
            Some(key) => self.settled_initializer(key, done, retry),
            None => {
                self.builder.ins().jump(done, &[]);
                Ok(())
            }
        }
    }

    /// Lower `guard`, the code that reads an initializer's state and runs the initializer where it
    /// has not run, and give up the lock [`Self::run_locked`] took on every way out of it: where
    /// `guard` ends, and on the way of any exception that leaves it, after whatever `guard` undid.
    /// `guard` ends at the point its paths join; what reads the built state follows the call.
    pub(super) fn guarding_initializer(
        &mut self,
        guard: &mut dyn FnMut(&mut Self, Retry) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let retry = self.retry_point();
        self.undone_on_failure(&mut |body| guard(body, retry), &mut |body| {
            body.leave_initializer(retry)
        })?;
        self.leave_initializer(retry)
    }

    /// A point the code that reads an initializer's state comes back to after a wait.
    fn retry_point(&mut self) -> Retry {
        let left_window = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            4,
            2,
        ));
        let none = self.builder.ins().iconst(types::I32, 0);
        self.builder
            .ins()
            .stack_store(types::I64, none, left_window, 0);
        let block = self.builder.create_block();
        self.builder.ins().jump(block, &[]);
        self.continue_in(block);
        Retry { block, left_window }
    }

    /// Where an initializer found not run goes on: a thread in a window closes it and reads the
    /// state again, since another thread may have started the initializer meanwhile.
    pub(super) fn run_locked(&mut self, retry: Retry) -> Result<(), Unsupported> {
        let Some(taken) = self.window_before("kt_initializer_enter")? else {
            return Ok(());
        };
        let again = self.builder.create_block();
        let locked = self.builder.create_block();
        self.builder.set_cold_block(again);
        self.builder.ins().brif(taken, again, &[], locked, &[]);
        self.continue_in(again);
        self.builder
            .ins()
            .stack_store(types::I64, taken, retry.left_window, 0);
        self.builder.ins().jump(retry.block, &[]);
        self.continue_in(locked);
        Ok(())
    }

    /// Give up the lock [`Self::run_locked`] took.
    fn leave_initializer(&mut self, retry: Retry) -> Result<(), Unsupported> {
        if !self.brackets("kt_initializer_enter") {
            return Ok(());
        }
        let left = self
            .builder
            .ins()
            .stack_load(types::I64, types::I32, retry.left_window, 0);
        self.window_after(Some(left))
    }

    /// A read that found the state of the initializer `key` names already published: go on to
    /// `done` when no thread is away inside an initializer, else wait for the initializer to end
    /// and read the state again from `retry`, so a waiter sees an initializer that failed as any
    /// later reader does.
    pub(super) fn settled_initializer(
        &mut self,
        key: Value,
        done: Block,
        retry: Retry,
    ) -> Result<(), Unsupported> {
        let away = self.file.import_data("kt_blocked_inits")?;
        let address = self.data_address(away);
        let blocked = self.builder.ins().load(types::I32, trusted(), address, 0);
        let wait = self.builder.create_block();
        self.builder.set_cold_block(wait);
        self.builder.ins().brif(blocked, wait, &[], done, &[]);
        self.continue_in(wait);
        let waited = self
            .runtime_call_unchecked("kt_initializer_wait", &[any()], Ty::Int, &[key])?
            .ok_or("an initializer wait without its answer")?;
        self.builder.ins().brif(waited, retry.block, &[], done, &[]);
        Ok(())
    }

    /// The body of function `function`, which may be an initializer: an enum's, a library file's,
    /// or a plain function's, which runs as it is.
    pub(super) fn function_body_under_the_lock(
        &mut self,
        function: usize,
        initialized_enum: Option<ClassId>,
        body: krusty::ir::ExprId,
    ) -> Result<(), Unsupported> {
        let is_file_initializer = self
            .file
            .ir
            .dependency_file_initializers
            .contains(&(function as krusty::ir::FunId));
        match initialized_enum {
            Some(class) => self.enum_initialization_under_the_lock(class, &mut |lowering| {
                lowering.statement(body)
            }),
            None if is_file_initializer => self.dependency_file_initialization_under_the_lock(body),
            None => self.statement(body),
        }
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// An enum's initializer: nothing when the enum is built, else `build` as an initializer no
    /// other thread can interleave with. The enum's own flag is read first, so the guard costs a
    /// use of a built enum one load and a branch.
    pub(super) fn enum_initialization_under_the_lock(
        &mut self,
        class: ClassId,
        build: &mut dyn FnMut(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let flag = self
            .file
            .ir
            .enum_initializers()
            .get(&class)
            .ok_or_else(|| declined!("an enum initializer without its flag"))?
            .initialized_flag;
        let slot = self.file.statics[flag as usize];
        self.guarding_initializer(&mut |body, retry| {
            let address = body.data_address(slot);
            let built = body.builder.ins().load(types::I8, trusted(), address, 0);
            let run = body.builder.create_block();
            let done = body.builder.create_block();
            let settled = body.builder.create_block();
            body.builder.ins().brif(built, settled, &[], run, &[]);
            body.continue_in(settled);
            body.settled_initializer(address, done, retry)?;
            body.continue_in(run);
            body.run_locked(retry)?;
            body.initializing_under_the_lock(address, build)?;
            if !body.terminated {
                body.builder.ins().jump(done, &[]);
            }
            body.continue_in(done);
            Ok(())
        })
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A library file's initializer, which common lowering writes as `if (done) return; done =
    /// true; <initializers>`: the flag is read first, so a use of an initialized file costs one
    /// load and a branch, and the flag is set and the initializers run as one initializer no
    /// other thread can interleave with. A thread that finds the flag set while another is away
    /// inside the initializers waits for them, as it does for a singleton.
    pub(super) fn dependency_file_initialization_under_the_lock(
        &mut self,
        body: krusty::ir::ExprId,
    ) -> Result<(), Unsupported> {
        let IrExpr::Block { stmts, .. } = self.file.ir.expr(body).clone() else {
            return Err(declined!("a library file initializer that is not a block"));
        };
        let [_check, mark, steps @ ..] = stmts.as_slice() else {
            return Err(declined!("a library file initializer without its flag"));
        };
        let IrExpr::SetStatic { index, .. } = self.file.ir.expr(*mark) else {
            return Err(declined!("a library file initializer without its flag"));
        };
        let slot = self.file.statics[*index as usize];
        let (mark, steps) = (*mark, steps.to_vec());
        self.guarding_initializer(&mut |body, retry| {
            let address = body.data_address(slot);
            let built = body.builder.ins().load(types::I8, trusted(), address, 0);
            let run = body.builder.create_block();
            let done = body.builder.create_block();
            let settled = body.builder.create_block();
            body.builder.ins().brif(built, settled, &[], run, &[]);
            body.continue_in(settled);
            body.settled_initializer(address, done, retry)?;
            body.continue_in(run);
            body.run_locked(retry)?;
            body.initializing_under_the_lock(address, &mut |body| {
                body.statement(mark)?;
                for step in &steps {
                    if body.terminated {
                        break;
                    }
                    body.statement(*step)?;
                }
                Ok(())
            })?;
            if !body.terminated {
                body.builder.ins().jump(done, &[]);
            }
            body.continue_in(done);
            Ok(())
        })
    }
}
