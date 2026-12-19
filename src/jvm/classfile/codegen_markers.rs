//! Emission of kotlinc's codegen `InlineMarker` calls, as krusty's stand-in instruction (see
//! [`CodegenMarker`]). Unlike the coroutine-site markers these are not erased when the method is
//! finished: they stay in the body until the coroutine transformer reads and removes them when the
//! class is written, exactly as kotlinc's transformer removes the calls its codegen left.

use super::{ClassWriter, CodeBuilder};
use crate::jvm::bytecode::{CodegenMarker, CODEGEN_MARKER_OP};

impl CodeBuilder {
    /// `InlineMarker.beforeInlineCall()` or `afterInlineCall()`.
    pub fn inline_call_marker(&mut self, before: bool) {
        if before {
            self.inline_bracket_live.push(!self.dead);
            self.op_u1(CODEGEN_MARKER_OP, CodegenMarker::BeforeInlineCall as u8, 0);
        } else {
            match self.inline_bracket_live.pop() {
                Some(true) => {
                    self.bytes.push(CODEGEN_MARKER_OP);
                    self.bytes.push(CodegenMarker::AfterInlineCall as u8);
                }
                Some(false) => {}
                None => self.op_u1(CODEGEN_MARKER_OP, CodegenMarker::AfterInlineCall as u8, 0),
            }
        }
    }

    /// An opening marker for which the emitter has reserved the stack spill's local words before
    /// allocating the inline lambda's frame marker. FixStack fills that exact reservation.
    pub fn inline_call_marker_with_reserved_locals(&mut self) {
        self.inline_bracket_live.push(!self.dead);
        self.op_u1(
            CODEGEN_MARKER_OP,
            CodegenMarker::BeforeInlineCallWithReservedLocals as u8,
            0,
        );
    }

    /// `InlineMarker.mark(id)`: the id as an ordinary constant, then the call that takes it.
    pub fn suspend_marker(&mut self, id: i32, cw: &mut ClassWriter) {
        self.push_int(id, cw);
        self.suspend_marker_call();
    }

    /// `InlineMarker.mark` call alone, taking the id already on the stack: a marker an inlined
    /// method node carries as the call it was decoded to.
    pub fn suspend_marker_call(&mut self) {
        self.op_u1(CODEGEN_MARKER_OP, CodegenMarker::Mark as u8, -1);
    }

    /// Save the live operand stack before entering a `try` region.
    pub fn save_stack_before_try(&mut self) {
        self.op_u1(
            CODEGEN_MARKER_OP,
            CodegenMarker::SaveStackBeforeTry as u8,
            0,
        );
    }

    /// Restore the saved operand stack on entering a `try` body or typed `catch` handler.
    pub fn restore_stack_in_try_catch(&mut self) {
        self.op_u1(
            CODEGEN_MARKER_OP,
            CodegenMarker::RestoreStackInTryCatch as u8,
            0,
        );
    }
}
