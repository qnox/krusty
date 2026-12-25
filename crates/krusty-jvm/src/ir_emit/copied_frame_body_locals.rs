//! The locals of a copied inline function's body, which end with the function's frame.
//!
//! kotlinc closes the callee's own locals at the end of the callee's method, after the `nop` that
//! stands for its return. The block holding the body closes before the frame block writes that
//! `nop`, so the body block's locals are held here until the frame block has been emitted.

use krusty::ir::IrDebugLocalProvenance;

use super::block_scope::{EmittedBlock, InlineBodyEntry, OpenBlock, OpenLocal};
use super::{CodeBuilder, Emitter, Label};
use krusty::ir::{ExprId, IrExpr, IrTypeOp};

/// An active spliced lambda frame expecting its immediate body block's locals to stay open until
/// the frame closes.
#[derive(Clone, Copy)]
struct SplicedLambdaBodyFrame {
    frame_depth: usize,
    body: ExprId,
    body_depth: Option<usize>,
}

/// The copied function frames being emitted and the body locals each is holding.
#[derive(Default)]
pub(super) struct CopiedFrameBodyLocals {
    /// The block depth of each frame, innermost last.
    frames: Vec<usize>,
    /// Closed body locals, by the depth of the frame they end with.
    held: Vec<(usize, OpenLocal)>,
    /// Enclosing spliced lambda frames whose direct body block's locals demote to `frame_depth`.
    lambda_frames: Vec<SplicedLambdaBodyFrame>,
}

impl CopiedFrameBodyLocals {
    pub(super) fn push_lambda_frame(&mut self, frame_depth: usize, body: ExprId) {
        self.lambda_frames.push(SplicedLambdaBodyFrame {
            frame_depth,
            body,
            body_depth: None,
        });
    }

    pub(super) fn pop_lambda_frame(&mut self, frame_depth: usize) {
        if self
            .lambda_frames
            .last()
            .is_some_and(|frame| frame.frame_depth == frame_depth)
        {
            self.lambda_frames.pop();
        }
    }

    pub(super) fn note_lambda_body_block(&mut self, block: ExprId, depth: usize) {
        if let Some(frame) = self.lambda_frames.last_mut() {
            if frame.body == block && frame.body_depth.is_none() {
                frame.body_depth = Some(depth);
            }
        }
    }

    pub(super) fn lambda_frame_depth_for_body(&mut self, depth: usize) -> Option<usize> {
        let frame = self.lambda_frames.last_mut()?;
        if frame.body_depth == Some(depth) {
            frame.body_depth = None;
            Some(frame.frame_depth)
        } else {
            None
        }
    }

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
                Some(IrDebugLocalProvenance::FunctionFrameMarker { .. })
            )
        })
    }

    /// The direct body block of a spliced lambda frame opened by `stmts`/`value` when that body is
    /// a plain lexical block (not a nested inline expansion or frame).
    pub(super) fn spliced_lambda_body_block(
        &self,
        _block: ExprId,
        stmts: &[ExprId],
        value: Option<ExprId>,
    ) -> Option<ExprId> {
        plain_lambda_body_block(self.ir, stmts, value)
    }
}

fn plain_lambda_body_block(
    ir: &krusty::ir::IrFile,
    stmts: &[ExprId],
    value: Option<ExprId>,
) -> Option<ExprId> {
    let marker_pos = stmts.iter().position(|&statement| {
        matches!(
            ir.debug_local_provenance(statement),
            Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
        )
    })?;
    let mut candidate = match &stmts[marker_pos + 1..] {
        [] => value?,
        [single] => *single,
        _ => return None,
    };
    while let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = ir.expr(candidate)
    {
        candidate = *arg;
    }
    // A lambda that returns locally is wrapped in an inline-return frame; its body is the block
    // that frame holds.
    let candidate = ir.inline_return_frame_body(candidate).unwrap_or(candidate);
    let IrExpr::Block {
        stmts: inner_stmts, ..
    } = ir.expr(candidate)
    else {
        return None;
    };
    if ir.external_inline_expansions.contains(&candidate)
        || ir.external_frame_closes.contains_key(&candidate)
        || ir.is_inline_copy(candidate)
        || super::block_scope::opens_spliced_lambda_frame(ir, inner_stmts)
        || inner_stmts.iter().any(|&statement| {
            matches!(
                ir.debug_local_provenance(statement),
                Some(krusty::ir::IrDebugLocalProvenance::FunctionFrameMarker { .. })
            )
        })
    {
        return None;
    }
    Some(candidate)
}

#[cfg(test)]
mod tests {
    use super::{plain_lambda_body_block, CopiedFrameBodyLocals};
    use krusty::ir::{IrDebugLocalProvenance, IrExpr, IrFile};

    #[test]
    fn lambda_frame_tracks_and_demotes_only_its_registered_body_depth() {
        let mut locals = CopiedFrameBodyLocals::default();
        locals.push_lambda_frame(1, 10);
        // An unrelated intermediate block does not claim the lambda body slot.
        locals.note_lambda_body_block(99, 2);
        assert_eq!(locals.lambda_frame_depth_for_body(2), None);

        locals.note_lambda_body_block(10, 2);
        // A nested inner block at depth 3 is left intact.
        assert_eq!(locals.lambda_frame_depth_for_body(3), None);
        // The lambda body block itself demotes to the enclosing frame depth.
        assert_eq!(locals.lambda_frame_depth_for_body(2), Some(1));
        // Demotion consumes the body depth so it does not fire again.
        assert_eq!(locals.lambda_frame_depth_for_body(2), None);

        locals.pop_lambda_frame(1);
        assert_eq!(locals.lambda_frame_depth_for_body(2), None);
    }

    #[test]
    fn nested_lambda_frames_match_innermost_first() {
        let mut locals = CopiedFrameBodyLocals::default();
        locals.push_lambda_frame(1, 10);
        locals.note_lambda_body_block(10, 2);
        locals.push_lambda_frame(2, 20);
        locals.note_lambda_body_block(20, 3);

        assert_eq!(locals.lambda_frame_depth_for_body(3), Some(2));
        locals.pop_lambda_frame(2);
        assert_eq!(locals.lambda_frame_depth_for_body(2), Some(1));
        locals.pop_lambda_frame(1);
    }

    #[test]
    fn rejects_nested_inline_expansions_as_plain_lambda_body_blocks() {
        let mut ir = IrFile::default();
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        ir.set_debug_local_provenance(
            marker,
            IrDebugLocalProvenance::LambdaFrameMarker {
                callee: None,
                implementation: 0,
                depth: 0,
                default_entry: false,
            },
        );
        let body = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        });
        assert_eq!(
            plain_lambda_body_block(&ir, &[marker], Some(body)),
            Some(body)
        );
        let returned = ir.add_expr(IrExpr::GetValue(0));
        assert_eq!(
            plain_lambda_body_block(&ir, &[marker, body], Some(returned)),
            Some(body)
        );

        ir.external_inline_expansions.insert(body);
        assert_eq!(plain_lambda_body_block(&ir, &[marker], Some(body)), None);
    }
}
