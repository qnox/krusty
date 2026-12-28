//! Where a thread keeps the state compiled code reads after every call.
//!
//! Without `-Xnative-parallel` the exception in flight is one global word, because only one thread
//! runs at a time. With it, each thread keeps its own in the block its thread pointer (`%fs` on
//! x86-64) addresses. Everything compiled code knows about that choice is in this file: how it
//! reaches the running thread's block, and where in the block each slot sits. The runtime has the
//! matching accessor, `kt_pending_slot`.

use cranelift_codegen::isa::CallConv;
use target_lexicon::Architecture;

use super::*;

/// `offsetof(KOsThread, pending)`, which `krusty_posix.h` asserts.
const THREAD_BLOCK_PENDING_OFFSET: i32 = 8;
/// `offsetof(KOsThread, record)`, which `krusty_posix.h` asserts.
const THREAD_BLOCK_RECORD_OFFSET: i32 = 16;

impl BodyLowering<'_, '_, '_> {
    /// The address of the running thread's block.
    ///
    /// A call to a runtime function of a few instructions (`mov %fs:0, %rax; mov %rax, (%rdi)`)
    /// under the convention that clobbers no register, so the caller's registers stay where they
    /// are. That convention allows no result, so the function stores the address through the
    /// argument, a slot of the caller's frame. When the compiler can read the thread pointer itself
    /// this becomes that read, and nothing else changes.
    fn thread_block(&mut self) -> Result<Value, Unsupported> {
        if !matches!(
            self.file.module.isa().triple().architecture,
            Architecture::X86_64
        ) {
            return Err(declined!(
                "-Xnative-parallel is supported on linux_x64 only; the thread block is not read on {}",
                self.file.module.isa().triple()
            ));
        }
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            8,
            3,
        ));
        let address = self.builder.ins().stack_addr(types::I64, slot, 0);
        let mut signature = self.file.signature_of(&[Ty::Long], Ty::Unit)?;
        signature.call_conv = CallConv::PreserveAll;
        let id = self
            .file
            .import_signature("kt_thread_block_preserved", signature)?;
        let function = self.func_ref(id);
        self.builder.ins().call(function, &[address]);
        Ok(self.builder.ins().load(types::I64, trusted(), address, 0))
    }

    /// The runtime's record of the running thread (`KThread`), for code that reaches it without
    /// the lock. Where the thread block cannot be read, a window's own record, which opening the
    /// window answered, stands in; a window is the only code that asks.
    pub(super) fn window_thread(&mut self, opened: Value) -> Result<Value, Unsupported> {
        if !matches!(
            self.file.module.isa().triple().architecture,
            Architecture::X86_64
        ) {
            return Ok(opened);
        }
        let block = self.thread_block()?;
        Ok(self
            .builder
            .ins()
            .load(types::I64, trusted(), block, THREAD_BLOCK_RECORD_OFFSET))
    }

    /// The runtime's record of the thread that runs this code, x86-64 only.
    pub(super) fn window_thread_of_caller(&mut self) -> Result<Value, Unsupported> {
        let block = self.thread_block()?;
        Ok(self
            .builder
            .ins()
            .load(types::I64, trusted(), block, THREAD_BLOCK_RECORD_OFFSET))
    }

    /// The exception in flight on the running thread, or zero.
    pub(super) fn load_pending_exception(&mut self) -> Result<Value, Unsupported> {
        if self.file.parallel {
            let block = self.thread_block()?;
            return Ok(self.builder.ins().load(
                types::I64,
                trusted(),
                block,
                THREAD_BLOCK_PENDING_OFFSET,
            ));
        }
        let slot = self.file.import_data("kt_pending")?;
        let address = self.data_address(slot);
        Ok(self.builder.ins().load(types::I64, trusted(), address, 0))
    }
}
