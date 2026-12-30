//! The JVM local an inline-expansion frame boundary occupies.
//!
//! Common IR records the boundary and its provenance. This pass materializes kotlinc's
//! `iconst_0; istore` and, when debug locals are recorded, the table name. The slot is not a
//! semantic value, so a coroutine spill plan does not recover it from the value-index space.

use super::frame_map::FrameKey;
use super::*;
use krusty::ir::IrDebugLocalProvenance;

impl Emitter<'_> {
    pub(super) fn emit_inline_frame_marker(
        &mut self,
        declaration: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        let pending = self
            .copied_frames
            .open
            .pop_if(|frame| frame.block_depth == self.block_depth);
        let default = pending.as_ref().and_then(|frame| frame.default);
        let default_body = pending.as_ref().and_then(|frame| {
            frame
                .default_body_scope
                .map(|scope| (scope, frame.default_call_line))
        });
        // Earlier numbered tables omit the outer call line when a default used a scope first.
        let defaults_numbered_scopes = default.is_some()
            && default_body.is_none()
            && pending
                .as_ref()
                .and_then(|frame| frame.scopes_numbered)
                .zip(self.inline_scopes.map(|scopes| scopes.inlined))
                .is_some_and(|(before, after)| after > before);
        if let Some(enclosing) = pending.as_ref().map(|frame| frame.enclosing_peak) {
            let reached = self.frame.end_peak(enclosing);
            if default.is_some() {
                self.frame.reserve_through(reached);
            }
        }
        let frame_start = pending
            .and_then(|frame| frame.start)
            .or_else(|| u16::try_from(code.bytes.len()).ok())
            .unwrap_or(u16::MAX);
        let reference_frame = self.open_reference_frame(declaration, code);
        let slot = self
            .frame
            .enter(FrameKey::InlineFrameMarker(declaration), Ty::Int);
        if let Some(default) = default {
            // The stub calls the real body on the default's line: an inline call evaluated inside
            // the default left no line in effect, so the call writes it again.
            if code.line_forgotten() {
                if let Some(line) = self.ir.source_line(default) {
                    self.mark_expression_line(default, line, code);
                }
            }
        }
        code.push_int(0, self.cw);
        store(Ty::Int, slot, code);
        if matches!(
            self.ir.debug_local_provenance(declaration),
            Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
        ) {
            code.open_inline_local_range(self.frame.size());
        }
        if default.is_some() {
            code.forget_line();
        }
        if !self.record_locals {
            return;
        }
        if super::super::debug_local_names::declared_name(self.ir, declaration).is_none() {
            self.run.set_emit_error(
                "an inline frame marker is missing the provenance its name requires".to_string(),
            );
            return;
        }
        let parent = self.active_inline_frame_identity();
        let Some(frame) = self.open_declared_local(declaration, slot, Ty::Int, code) else {
            return;
        };
        if let Some(reference_frame) = reference_frame {
            self.list_reference_frame(reference_frame, frame);
        }
        self.open_inline_scope_frame(
            declaration,
            frame,
            parent,
            default.map(|default| (defaults_numbered_scopes, default)),
            default_body,
            code,
        );
        // Operands are evaluated and opened before the frame marker, but semantically belong to
        // the frame it starts. Bind both their range start and their table-order identity here.
        // Only this expansion's own operands are bound: an operand already bound while a later
        // operand runs an inline call of its own belongs to the enclosing block, not that call.
        let depth = self.block_depth;
        for local in &mut self.open_locals {
            if local.inline_operand && local.inline_frame.is_none() && local.depth == depth {
                // A default evaluated inside the frame starts its range after its own store.
                if local.start <= frame_start {
                    local.start = frame_start;
                }
                local.inline_frame = Some(frame);
            }
        }
    }

    /// kotlinc opens a frame for a reference adapter ahead of the lambda marker of its expansion.
    /// Stores that frame's local and returns its name, slot and range start.
    fn open_reference_frame(
        &mut self,
        declaration: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) -> Option<(String, u16, u16)> {
        let Some(IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. }) =
            self.ir.debug_local_provenance(declaration)
        else {
            return None;
        };
        let name = crate::reference_frames::expanded_name(self.ir, self.function?, implementation)?;
        let slot = self
            .frame
            .enter(FrameKey::ReferenceFrameMarker(declaration), Ty::Int);
        code.push_int(0, self.cw);
        store(Ty::Int, slot, code);
        Some((name, slot, u16::try_from(code.bytes.len()).ok()?))
    }

    /// List the reference frame's local ahead of the lambda marker that opened `frame`, ending
    /// where that marker does.
    fn list_reference_frame(&mut self, (name, slot, start): (String, u16, u16), frame: u64) {
        let Some(marker) = self
            .open_locals
            .iter()
            .position(|local| local.opens_inline_frame && local.inline_frame == Some(frame))
        else {
            return;
        };
        let descriptor = self.open_locals[marker].descriptor.clone();
        let local = super::block_scope::OpenLocal {
            depth: self.open_locals[marker].depth,
            slot,
            start,
            name,
            descriptor,
            inline_operand: false,
            parameter_order: false,
            inline_frame: Some(frame),
            opens_inline_frame: false,
            precedes_recorded_locals: false,
            precedes_marker: true,
            destructured_parameter_component: false,
            destructured_lambda: false,
            explicit_end: None,
            lambda_outermost: false,
            finally: super::try_emission::FinallyLocalState::new(&self.return_finalizers),
        };
        // After the marker, so that the marker is already in the table when this row is added.
        self.open_locals.insert(marker + 1, local);
    }
}
