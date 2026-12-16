//! The locals of a copied inline function's body, which end with the function's frame.
//!
//! kotlinc closes the callee's own locals at the end of the callee's method, after the `nop` that
//! stands for its return. The block holding the body closes before the frame block writes that
//! `nop`, so the body block's locals are held here until the frame block has been emitted.

use krusty::ir::IrDebugLocalProvenance;

use super::block_scope::{EmittedBlock, InlineBodyEntry, OpenBlock, OpenLocal};
use super::{CodeBuilder, Emitter, Label};
use krusty::ir::{ExprId, IrExpr};

/// The copied function frames being emitted and the body locals each is holding.
#[derive(Default)]
pub(super) struct CopiedFrameBodyLocals {
    /// The block depth of each frame, innermost last.
    frames: Vec<usize>,
    /// Closed body locals, by the depth of the frame they end with.
    held: Vec<(usize, OpenLocal)>,
}

impl CopiedFrameBodyLocals {
    /// The locals of `closed` that stay open until the innermost frame ends, when the block being
    /// closed at `depth` is that frame's body; the rest are returned to be recorded now.
    pub(super) fn hold(&mut self, depth: usize, closed: Vec<OpenLocal>) -> Vec<OpenLocal> {
        let Some(&frame) = self.frames.last().filter(|&&frame| frame + 1 == depth) else {
            return closed;
        };
        let (held, now): (Vec<_>, Vec<_>) = closed
            .into_iter()
            .partition(|local| !local.opens_inline_frame && local.explicit_end.is_none());
        self.held
            .extend(held.into_iter().map(|local| (frame, local)));
        now
    }

    fn take(&mut self, frame: usize) -> Vec<OpenLocal> {
        let (taken, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|(owner, _)| *owner == frame);
        self.held = rest;
        taken.into_iter().map(|(_, local)| local).collect()
    }
}

impl Emitter<'_> {
    /// [`Self::emit_open_block`] for a block that is the frame of a plain inline function when
    /// `entry` names its copied function. The frame's body locals are recorded once the block is
    /// emitted.
    pub(super) fn emit_open_block_with_frame_body(
        &mut self,
        input: OpenBlock,
        terminal_target: Option<Label>,
        entry: InlineBodyEntry,
        code: &mut CodeBuilder,
    ) -> EmittedBlock {
        let frame = entry
            .copied_function
            .filter(|&block| self.opens_plain_function_frame(block))
            .map(|_| self.block_depth + 1);
        if let Some(depth) = frame {
            self.copied_frames.body_locals.frames.push(depth);
        }
        let emitted = self.emit_open_block(input, terminal_target, entry, true, code);
        if let Some(depth) = frame {
            self.copied_frames.body_locals.frames.pop();
            let held = self.copied_frames.body_locals.take(depth);
            let end = code.bytes.len().min(u16::MAX as usize) as u16;
            self.record_open_locals(held, |local| Some(end.saturating_sub(local.start)), code);
        }
        emitted
    }

    /// Whether `block` opens the frame of an inline function proper, not of an inline accessor.
    fn opens_plain_function_frame(&self, block: ExprId) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return false;
        };
        stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::FunctionFrameMarker)
            )
        })
    }
}
