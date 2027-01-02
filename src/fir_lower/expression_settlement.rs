//! Post-lowering bookkeeping attached to a lowered FIR expression's IR nodes.

use crate::fir::{FirExprId, FirExprKind, OriginId, SyntheticOriginKind};
use crate::ir::{ExprId, IrNodeOrigin};

use super::{BodyLowering, LoweringState};

pub(super) struct LoweredExpressionOutcome<'a> {
    pub(super) expression_id: FirExprId,
    pub(super) kind: &'a FirExprKind,
    pub(super) origin: OriginId,
    pub(super) lowered: ExprId,
    pub(super) first_generated: usize,
    pub(super) builtin_call: Option<crate::ir::IrBuiltinCall>,
    pub(super) immediate_splice: bool,
    pub(super) ends_inlined_call: bool,
}

impl BodyLowering<'_> {
    /// Records provenance, source positions, IR origins, and reference lifting for `outcome`,
    /// then marks `expression_id` as lowered.
    pub(super) fn finish_lowered_expression(&mut self, outcome: LoweredExpressionOutcome<'_>) {
        let LoweredExpressionOutcome {
            expression_id,
            kind,
            origin,
            lowered,
            first_generated,
            builtin_call,
            immediate_splice,
            ends_inlined_call,
        } = outcome;
        // A lambda's own provenance went to its node above; the references in its body carry
        // theirs.
        if !matches!(kind, FirExprKind::Lambda { .. }) {
            self.record_callable_reference_provenance(expression_id, first_generated);
        }
        let call_line = self.body.expression_debug_lines(expression_id).source;
        let debug = self.expression_position(expression_id, kind);
        // The array instructions take the first element's line. The factory call's own line stays
        // on the vararg: the JVM lambda-offset pass still moves a lambda argument onto that call,
        // which ran while the factory was a call. An empty factory (`arrayOf()`) keeps its own
        // position too, and the line says its array is a factory's vararg, which `emptyArray()`'s
        // is not.
        let factory_line = match kind {
            FirExprKind::ArrayLiteral {
                vararg_factory: true,
                ..
            } if call_line != 0 => Some(call_line),
            _ => None,
        };
        // The builtin call this node realizes, when lowering made a node of its own for it.
        if debug.source != 0 {
            if let Some(call) = builtin_call.filter(|_| lowered as usize >= first_generated) {
                self.ir.builtin_calls.insert(lowered, call);
            }
        }
        if immediate_splice {
            let empty_unit_block = self.ir.is_unit_only_scaffolding(lowered);
            self.ir.clear_position(lowered);
            if empty_unit_block && debug.source != 0 {
                self.ir.set_source_line(lowered, debug.source);
            }
            if debug.end != 0 {
                self.ir.set_end_line(lowered, debug.end);
            }
            self.settle_inline_expansion_positions(first_generated);
        } else {
            self.stamp_expression(debug, lowered, first_generated);
        }
        if let Some(line) = factory_line {
            self.ir.set_factory_line(lowered, line);
        }
        self.record_expression_origins(first_generated, lowered, origin);
        if immediate_splice {
            self.ir.fir_origins.insert(
                lowered,
                IrNodeOrigin::Synthetic {
                    cause: origin,
                    kind: SyntheticOriginKind::DirectInvokeBlock,
                },
            );
        } else if ends_inlined_call {
            self.ir.fir_origins.insert(
                lowered,
                IrNodeOrigin::Synthetic {
                    cause: origin,
                    kind: SyntheticOriginKind::InlinedCall,
                },
            );
        }
        super::local_callables::record_reference_lifting(
            self.body,
            self.index,
            self.ir,
            expression_id,
            first_generated,
        );
        self.set_expression_state(expression_id, LoweringState::Lowered(lowered));
    }

    /// Attach the naming provenance of a source callable reference to the one reference node its
    /// lowering produced. A reference whose owner has no common-IR class keeps no provenance.
    fn record_callable_reference_provenance(
        &mut self,
        expression_id: FirExprId,
        first_generated: usize,
    ) {
        // A receiver that is itself a reference (`create2(create("D")::test)::test`) is lowered
        // first and already owns its node. This expression owns the reference that is still unnamed.
        let mut references = (first_generated..self.ir.exprs.len()).filter(|&raw| {
            let unnamed = !self
                .ir
                .callable_reference_provenance
                .contains_key(&(raw as u32));
            unnamed
                && (matches!(
                    self.ir.exprs[raw],
                    crate::ir::IrExpr::CallableReference(_)
                ) || matches!(
                    &self.ir.exprs[raw],
                    crate::ir::IrExpr::Checked(checked_op)
                        if matches!(&**checked_op, crate::ir::IrCheckedOperation::PropertyReference { .. })
                ))
        });
        let (Some(reference), None) = (references.next(), references.next()) else {
            return;
        };
        self.record_generated_class_provenance(expression_id, reference);
    }
}
