//! The debug-probe check kotlinc writes after a `suspendCoroutineUninterceptedOrReturn` block.
//!
//! The block's `Any?` result is `COROUTINE_SUSPENDED` when it suspended, and kotlinc then reports
//! the suspension to the debug probes with the continuation the block was given, leaving the
//! result on the stack: `dup; getCOROUTINE_SUSPENDED; if_acmpne L; <continuation>;
//! probeCoroutineSuspended; L:`, written at the call's own line.

use super::{load, Emitter};
use crate::suspend::ProbedContinuation;
use krusty::ir::ExprId;
use krusty::jvm::classfile::CodeBuilder;
use krusty::types::Ty;

const CONTINUATION: &str = "kotlin/coroutines/Continuation";

impl Emitter<'_> {
    /// Follow `point`, when it is an unintercepted intrinsic suspension point, with its probe.
    pub(super) fn probe_intrinsic_suspension(&mut self, point: ExprId, code: &mut CodeBuilder) {
        if !self.ir.is_unintercepted_suspension(point) {
            return;
        }
        // A block the transformer takes probes the fake continuation it was given; one in a body
        // kept for inlining probes the `$completion` it borrows, cast as the primitive's own
        // body casts it, since no optimizer runs over that body.
        let mut always_cast = false;
        let declared = match self.is_transformed_block(point) {
            true if self.borrows_caller_continuation() => {
                let Some(slot) = self.continuation_slot else {
                    self.run.set_emit_error(
                        "a body kept for inlining has no completion slot".to_string(),
                    );
                    return;
                };
                always_cast = true;
                Some((slot, Ty::obj(CONTINUATION)))
            }
            true => None,
            false => {
                let Some(&continuation) = self.intrinsic_probe_continuations.get(&point) else {
                    self.run.set_emit_error(
                        "an unintercepted suspension point has no CPS continuation binding"
                            .to_string(),
                    );
                    return;
                };
                let binding = match continuation {
                    ProbedContinuation::Value(value) => {
                        let Some(&binding) = self.slots.get(&value) else {
                            self.run.set_emit_error(
                                "a probed continuation has no declared value slot".to_string(),
                            );
                            return;
                        };
                        binding
                    }
                    ProbedContinuation::Machine => {
                        let Some(slot) = self.continuation_slot else {
                            self.run.set_emit_error(
                                "a machine-probed continuation is outside an emitted machine"
                                    .to_string(),
                            );
                            return;
                        };
                        (slot, Ty::obj(CONTINUATION))
                    }
                };
                Some(binding)
            }
        };
        // The block ran as an inlined body, after which the mapper forgot its line: the call's
        // line is written afresh at the probe.
        if let Some(line) = self.ir.source_line(point) {
            self.mark_expression_line(point, line, code);
        }
        let resumed = code.new_label();
        code.dup();
        let suspended = self.cw.methodref(
            "kotlin/coroutines/intrinsics/IntrinsicsKt",
            "getCOROUTINE_SUSPENDED",
            "()Ljava/lang/Object;",
        );
        code.invokestatic(suspended, 0, 1);
        code.if_acmpne(resumed);
        match declared {
            Some((slot, ty)) => {
                load(ty, slot, code);
                // A machine's continuation is its own class; the probe takes the interface.
                if always_cast || ty != Ty::obj(CONTINUATION) {
                    let interface = self.cw.class_ref(CONTINUATION);
                    code.checkcast(interface);
                }
            }
            None => self.load_fake_continuation(code),
        }
        let probe = self.cw.methodref(
            "kotlin/coroutines/jvm/internal/DebugProbesKt",
            "probeCoroutineSuspended",
            "(Lkotlin/coroutines/Continuation;)V",
        );
        code.invokestatic(probe, 1, 0);
        self.bind(resumed, code);
    }
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test_with_probe_continuations;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{IrConst, IrExpr, IrFile, IrFunction, IrIntrinsicSuspensionPoint};
    use krusty::types::Ty;

    #[test]
    fn an_unintercepted_point_without_a_cps_binding_fails_emission() {
        let mut ir = IrFile::default();
        let point = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.intrinsic_suspension_points.insert(
            point,
            IrIntrinsicSuspensionPoint {
                result: Ty::nullable(Ty::obj("kotlin/Any")),
                kept_call: None,
            },
        );
        ir.add_fun(IrFunction {
            name: "point".into(),
            // Keep the fixture CPS-shaped while deliberately omitting only the authoritative
            // point-to-continuation binding under test.
            params: vec![Ty::obj(super::CONTINUATION)],
            ret: Ty::nullable(Ty::obj("kotlin/Any")),
            body: Some(point),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        let continuations = crate::suspend::IntrinsicProbeContinuations::default();
        let run = EmitRun::default();

        assert!(
            emit_for_test_with_probe_continuations(&ir, "TestKt", &run, &continuations).is_none(),
            "an invalid probe fact must not produce a class file"
        );
        assert_eq!(
            run.emit_error().as_deref(),
            Some("an unintercepted suspension point has no CPS continuation binding"),
        );
    }
}
