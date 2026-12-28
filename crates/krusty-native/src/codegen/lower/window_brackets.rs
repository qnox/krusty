//! Runtime calls made by a thread that runs without the mutator lock (`-Xnative-parallel`).
//!
//! A thread can be in an unlocked window when it reaches any compiled code, so a call of a runtime
//! function that reaches shared state takes the lock back first and gives it up again after
//! (`runtime/entries.tsv` lists those functions). Which state the thread is in is read at run time:
//! `kt_open_windows` is zero while no thread is in a window, which is the one load a thread pays
//! otherwise, and a thread that finds it not zero asks its own record. An exception the call leaves
//! pending is checked before the window opens again, and its path stays locked: either state is
//! valid anywhere, so the thread opens a window again at the next one it reaches.

use target_lexicon::Architecture;

use super::*;

/// `offsetof(KThread, released)` on x86-64, which `krusty_internal.h` asserts.
const THREAD_RELEASED_OFFSET: i32 = 128;

impl BodyLowering<'_, '_, '_> {
    /// Whether a call of `symbol` is bracketed.
    fn brackets(&self, symbol: &str) -> bool {
        self.file.parallel
            && matches!(
                self.file.module.isa().triple().architecture,
                Architecture::X86_64
            )
            && self.window.is_none()
            && !symbol.starts_with("kt_window_")
            && crate::runtime_shared_state::reaches(symbol)
    }

    /// Take the lock back when this thread is in a window. Answers whether it did, as a value that
    /// [`Self::window_after`] consumes, or nothing when the call is not bracketed.
    pub(super) fn window_before(&mut self, symbol: &str) -> Result<Option<Value>, Unsupported> {
        if !self.brackets(symbol) {
            return Ok(None);
        }
        let flag = self.file.import_data("kt_open_windows")?;
        let address = self.data_address(flag);
        let open = self.builder.ins().load(types::I32, trusted(), address, 0);
        let checking = self.builder.create_block();
        let acquiring = self.builder.create_block();
        let proceed = self.builder.create_block();
        self.builder.append_block_param(proceed, types::I32);
        self.builder.set_cold_block(checking);
        self.builder.set_cold_block(acquiring);
        let none = self.builder.ins().iconst(types::I32, 0);
        self.builder
            .ins()
            .brif(open, checking, &[], proceed, &[BlockArg::Value(none)]);

        self.builder.switch_to_block(checking);
        self.builder.seal_block(checking);
        let record = self.window_thread_of_caller()?;
        let released =
            self.builder
                .ins()
                .load(types::I8, trusted(), record, THREAD_RELEASED_OFFSET);
        let none = self.builder.ins().iconst(types::I32, 0);
        self.builder
            .ins()
            .brif(released, acquiring, &[], proceed, &[BlockArg::Value(none)]);

        self.builder.switch_to_block(acquiring);
        self.builder.seal_block(acquiring);
        self.runtime_call_unchecked("kt_window_close", &[Ty::Long], Ty::Unit, &[record])?;
        let one = self.builder.ins().iconst(types::I32, 1);
        self.builder.ins().jump(proceed, &[BlockArg::Value(one)]);

        self.builder.switch_to_block(proceed);
        self.builder.seal_block(proceed);
        Ok(Some(self.builder.block_params(proceed)[0]))
    }

    /// Give the lock up again when [`Self::window_before`] took it.
    pub(super) fn window_after(&mut self, taken: Option<Value>) -> Result<(), Unsupported> {
        let Some(taken) = taken else {
            return Ok(());
        };
        let reopening = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.set_cold_block(reopening);
        self.builder.ins().brif(taken, reopening, &[], done, &[]);
        self.builder.switch_to_block(reopening);
        self.builder.seal_block(reopening);
        self.runtime_call_unchecked("kt_window_open", &[], Ty::Long, &[])?;
        self.builder.ins().jump(done, &[]);
        self.builder.switch_to_block(done);
        self.builder.seal_block(done);
        Ok(())
    }
}
