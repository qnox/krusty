//! Safepoint polls: where a running thread offers to give the mutator lock to one that has waited.
//!
//! A poll is one load of the runtime's request word and a branch to a block laid out of line, so
//! a loop pays nothing while nobody asks (`kt_safepoint_requested`, set by a thread that waited a
//! whole time slice for the lock). The block calls the runtime through a convention under which
//! the call clobbers NO register: with an ordinary call the allocator would keep the loop's values
//! in callee-saved registers on the chance the call happens, which measured +6% on a numeric loop.
//! Cranelift's `preserve_all` convention exists on x86-64 and AArch64; riscv64 has none, so there
//! the call is an ordinary one and the loop pays that price.

use cranelift_codegen::isa::CallConv;
use target_lexicon::Architecture;

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// Emit a poll at the current position, which a loop's back edge passes on every iteration.
    pub(super) fn safepoint_poll(&mut self) -> Result<(), Unsupported> {
        let flag = self.file.import_data("kt_safepoint_requested")?;
        let address = self.data_address(flag);
        let requested = self.builder.ins().load(types::I64, trusted(), address, 0);
        let yield_block = self.builder.create_block();
        let continuation = self.builder.create_block();
        self.builder.set_cold_block(yield_block);
        self.builder
            .ins()
            .brif(requested, yield_block, &[], continuation, &[]);
        self.builder.switch_to_block(yield_block);
        self.builder.seal_block(yield_block);
        match self.file.module.isa().triple().architecture {
            Architecture::Riscv64(_) => {
                self.runtime_call_unchecked("kt_safepoint_slow", &[], Ty::Unit, &[])?;
            }
            _ => {
                let mut signature = self.file.signature_of(&[], Ty::Unit)?;
                signature.call_conv = CallConv::PreserveAll;
                let id = self
                    .file
                    .import_signature("kt_safepoint_slow_preserved", signature)?;
                let function = self.func_ref(id);
                self.builder.ins().call(function, &[]);
            }
        }
        self.builder.ins().jump(continuation, &[]);
        self.builder.switch_to_block(continuation);
        self.builder.seal_block(continuation);
        Ok(())
    }
}
