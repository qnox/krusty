//! Operand sequencing: evaluation order, spilling across operands that cannot carry the stack, and the
//! representation adapter each consumer applies as an operand lands.

use super::backend_temporaries::TemporaryLease;
use super::call_operands::DescriptorArityMismatch;
use super::*;
use krusty::ir::IrDebugLocalProvenance;

/// Whether a sequence's consumer materializes each operand at its own slot type.
#[derive(Clone, Copy)]
enum OperandUse<'s> {
    /// The adapter coerces to the consumer's slot, so an erased generic result stays erased.
    Materialized,
    /// As `Materialized`, with each operand's physical slot known before it is emitted. An erased
    /// scalar result bound for a reference slot is consumed as the box its callee returned, as
    /// kotlinc coerces the call's own `Object` value straight to the slot.
    Slots(&'s [Ty]),
    /// A reference comparison consumes an erased scalar result as the box already occupying its
    /// generic `Object` slot. Other values materialize normally and scalars are boxed by the
    /// comparison's adapter.
    ReferenceComparison,
    /// No adapter: each operand arrives at its own checked type.
    AsEmitted,
}

/// The operands of a sequence whose consumer does not materialize them at their exact slot, so
/// they keep their smart casts (see [`Emitter::slot_operands`]).
#[derive(Clone, Copy)]
pub(super) enum KeptSmartCasts {
    /// Every operand is materialized at its slot.
    None,
    /// A call's `leading` operands (a dispatch or extension receiver, whose slot is the class the
    /// call names, not a type the receiver is materialized at) and its continuation (a
    /// `Continuation` passed through as is).
    CallReceivers { call: u32, leading: usize },
}

/// The last operand that cannot carry the operands below it: an invoke of an inline lambda
/// parameter returning a scalar, or an operand that reads such an invoke's result through casts.
#[derive(Clone, Copy)]
enum LastInvoke {
    Scalar(Ty),
    Within(u32),
}

impl Emitter<'_> {
    /// What a consumer that materializes `expression` at its own exact physical slot reads in its
    /// place. A smart cast is kotlinc's `IMPLICIT_CAST`, which its JVM codegen emits as the
    /// unnarrowed operand (`ExpressionCodegen.visitTypeOperator`); the consumer then materializes
    /// that value at its slot (`PromisedValue.materializeAt`, `StackValue.coerce`), which writes
    /// the only `checkcast`, none for an `Object` slot.
    pub(super) fn slot_operand(&self, expression: u32) -> u32 {
        self.consumed_implicit_cast_operand(expression)
            .unwrap_or(expression)
    }

    /// [`Self::slot_operand`] for each operand of a sequence whose consumer materializes it at its
    /// slot. This is the one step every such consumer applies to its operands before it sequences
    /// them: call arguments (source, descriptor, virtual and `$default`), constructor arguments,
    /// `FunctionN.invoke` and inlined function-value arguments, and comparison operands. `kept`
    /// names the operands it does not materialize, which keep their casts.
    pub(super) fn slot_operands(&self, ops: &[u32], kept: KeptSmartCasts) -> Vec<u32> {
        ops.iter()
            .enumerate()
            .map(|(index, &operand)| {
                let keeps = match kept {
                    KeptSmartCasts::None => false,
                    KeptSmartCasts::CallReceivers { call, leading } => {
                        index.checked_sub(leading).is_none_or(|argument| {
                            self.default_call_operands.is_continuation(call, argument)
                        })
                    }
                };
                if keeps {
                    operand
                } else {
                    self.slot_operand(operand)
                }
            })
            .collect()
    }

    /// Emit `expression` alone for a consumer that materializes it at the reference `slot`,
    /// answering the type left on the stack. Only a deferred smart cast needs the consumer's own
    /// cast here; any other value is emitted as it is.
    pub(super) fn emit_operand_at_slot(
        &mut self,
        expression: u32,
        slot: Ty,
        code: &mut CodeBuilder,
    ) -> Ty {
        let operand = self.slot_operand(expression);
        if operand == expression {
            self.emit_value(expression, code);
            return self.value_ty(expression);
        }
        let source = self.emit_consumed_operand(operand, code);
        self.coerce_reference_on_stack(source, slot, code);
        slot
    }

    /// Emit one operand bound for a known physical parameter slot, retaining its erased reference
    /// representation so the slot adapter emits any required `checkcast` (or omits it for `Object`).
    pub(super) fn emit_slot_operand(&mut self, o: u32, slot: Ty, code: &mut CodeBuilder) -> Ty {
        // A reference slot takes an array element or a call that already returned its
        // wrapper. Unboxing that value and boxing a new one is not what kotlinc emits,
        // and the producer is not a proof the value is non-null.
        if !ir_ty_to_jvm(&slot).is_jvm_scalar() {
            if let Some(wrapper) = self.emit_retained_array_element(o, code) {
                return wrapper;
            }
            if let Some(wrapper) = self.emit_retained_wrapper(o, code) {
                return wrapper;
            }
        }
        match self.emit_erased_scalar_box(o, slot, code) {
            Some(erased) => erased,
            None => self.emit_consumed_operand(o, code),
        }
    }

    /// Push `ops` onto the stack in order. If a later op cannot carry the ones before it (see
    /// [`Self::spills_operand_prefix`]), evaluate all ops into temps first, then load them.
    pub(super) fn emit_operands(&mut self, ops: &[u32], code: &mut CodeBuilder) {
        self.sequence_operands(None, ops, code, OperandUse::AsEmitted, |_, _, _| {});
    }

    /// Whether an operand held on the stack below `e` must be spilled to a temporary.
    ///
    /// A transfer to a loop outside the subtree cannot see a value left on the stack, and a
    /// suspension cannot carry an unrecorded prefix. `try`/`catch` is not pre-spilled here:
    /// `emit_try` brackets its live entry stack with `saveStackBeforeTry`/`restoreStackInTryCatch`
    /// so FixStack saves and reloads it into the body and typed handlers. Loops entered with a live
    /// stack save and restore it via FixStack markers as well, and transfers targeting inner loops
    /// inside `e` keep the prefix saved by that loop's bracket or inline return frame. An ordinary
    /// inline branch is not such a boundary. A closure's template is not in this subtree either:
    /// it runs in the closure method, so a `use` spliced there does not spill the receiver of the
    /// call that creates the closure. An inline call that splices the template does, because the
    /// handler is then in this method.
    pub(super) fn must_spill_across(&self, e: u32) -> bool {
        let mut visited_finalizers = HashSet::default();
        self.must_spill_across_with(e, &mut visited_finalizers, &mut Vec::new())
    }

    /// A suspend lambda spliced into a regenerated copy stands where kotlinc's `$$forInline` body
    /// invoked it: the operands below it are held in locals across it as across any suspension.
    pub(super) fn is_spliced_suspend_lambda_in_copy(&self, mut e: u32) -> bool {
        if self.regenerated_inline_template().is_none() {
            return false;
        }
        loop {
            match self.ir.expr(e) {
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() => e = *value,
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => e = *arg,
                IrExpr::Block { stmts, .. } => return self.binds_inlined_suspend_lambda(stmts),
                _ => return false,
            }
        }
    }

    fn must_spill_across_with<'a>(
        &'a self,
        e: u32,
        visited_finalizers: &mut HashSet<u32>,
        inner_loops: &mut Vec<Option<&'a str>>,
    ) -> bool {
        if self.machine_suspensions.contains_key(&e)
            || self.is_inlined_invoke(e)
            || self.is_spliced_suspend_lambda_in_copy(e)
        {
            return true;
        }
        match self.ir.expr(e) {
            IrExpr::While {
                cond,
                body,
                update,
                post_test,
                label,
                ..
            } => {
                if !*post_test
                    && self.must_spill_across_with(*cond, visited_finalizers, inner_loops)
                {
                    return true;
                }
                inner_loops.push(label.as_deref());
                let spills = self.must_spill_across_with(*body, visited_finalizers, inner_loops)
                    || update.is_some_and(|u| {
                        self.must_spill_across_with(u, visited_finalizers, inner_loops)
                    })
                    || (*post_test
                        && self.must_spill_across_with(*cond, visited_finalizers, inner_loops));
                inner_loops.pop();
                spills
            }
            IrExpr::Break { label, .. } | IrExpr::Continue { label } => {
                let targets_inner = match label.as_deref() {
                    None => !inner_loops.is_empty(),
                    Some(name) => inner_loops.contains(&Some(name)),
                };
                !targets_inner && self.loop_transfer_must_spill(label, visited_finalizers)
            }
            IrExpr::Lambda { captures, .. } => captures.iter().any(|&capture| {
                self.must_spill_across_with(capture, visited_finalizers, inner_loops)
            }),
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Static {
                owner,
                name,
                descriptor,
                inline,
            } = &**call_callee
                && inline.can_inline() =>
            {
                self.bodies
                    .body(&owner.render(), name, descriptor)
                    .is_some_and(|body| !body.handlers.is_empty())
                    || dispatch_receiver.is_some_and(|receiver| {
                        self.must_spill_across_with(receiver, visited_finalizers, inner_loops)
                    })
                    || args.iter().any(|&argument| {
                        self.must_spill_across_with(argument, visited_finalizers, inner_loops)
                            || self.spliced_closure_must_spill(
                                argument,
                                visited_finalizers,
                                inner_loops,
                            )
                    })
            }
            _ => {
                let mut spill = false;
                krusty::ir::for_each_child(&self.ir.exprs, e, &mut |c| {
                    spill =
                        spill || self.must_spill_across_with(c, visited_finalizers, inner_loops);
                });
                spill
            }
        }
    }

    /// Whether a `break`/`continue` must spill the live operand prefix below it.
    ///
    /// A transfer to an open loop in the current frame (or an inner loop inside the checked
    /// operand subtree) pops live operands before jumping instead of forcing an outer spill,
    /// unless an enclosing `finally` it crosses itself clears the stack (e.g. contains a `try`).
    /// Transfers leaving a lambda node or targeting an unopened inner loop still spill.
    fn loop_transfer_must_spill(
        &self,
        label: &Option<String>,
        visited_finalizers: &mut HashSet<u32>,
    ) -> bool {
        match self.loop_transfer_target(label) {
            Some(super::non_local_jumps::LoopTransferTarget::Own(open)) => {
                for &finalizer in &self.return_finalizers[open.finalizer_depth..] {
                    if !visited_finalizers.insert(finalizer) {
                        continue;
                    }
                    let spills =
                        self.must_spill_across_with(finalizer, visited_finalizers, &mut Vec::new());
                    visited_finalizers.remove(&finalizer);
                    if spills {
                        return true;
                    }
                }
                false
            }
            Some(super::non_local_jumps::LoopTransferTarget::Outer(_)) | None => true,
        }
    }

    /// The template of a lambda argument an inline call splices into this method. Creating the
    /// lambda does not emit that template; the splice does.
    fn spliced_closure_must_spill<'a>(
        &'a self,
        argument: u32,
        visited_finalizers: &mut HashSet<u32>,
        inner_loops: &mut Vec<Option<&'a str>>,
    ) -> bool {
        match self.ir.expr(argument) {
            IrExpr::Lambda {
                inline_body: Some(body),
                ..
            } => self.must_spill_across_with(*body, visited_finalizers, inner_loops),
            _ => false,
        }
    }

    /// Whether `e` is a suspend lambda's invocation spliced in place, a block that binds the
    /// invocation's continuation, whose body suspends.
    pub(super) fn is_suspending_lambda_invocation(&self, e: u32) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(e) else {
            return false;
        };
        if !stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::InlineLambdaContinuation { .. })
            )
        }) {
            return false;
        }
        let mut pending = vec![e];
        while let Some(expression) = pending.pop() {
            if self.is_suspension_point(expression) || self.transformed_result(expression).is_some()
            {
                return true;
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        false
    }

    /// Whether `e` is itself a suspension point of the method's machine or an inlined invoke.
    pub(super) fn is_suspension_point(&self, e: u32) -> bool {
        self.machine_suspensions.contains_key(&e)
            || self.is_inlined_invoke(e)
            || self.is_spliced_suspend_lambda_in_copy(e)
    }

    /// Whether `e` is, or has among its operands, a suspension point of the method's machine or an
    /// inlined invoke.
    pub(super) fn contains_suspension_point(&self, e: u32) -> bool {
        let mut found = self.is_suspension_point(e);
        krusty::ir::for_each_child(&self.ir.exprs, e, &mut |child| {
            found = found || self.contains_suspension_point(child);
        });
        found
    }

    /// Whether operands already on the stack must be moved to temporaries before `e` is emitted.
    ///
    /// kotlinc keeps an operand prefix on the stack across ordinary branches in a later operand
    /// (an Elvis, a `when`, a comparison), and final-body dataflow carries it through every edge.
    /// Only a boundary that cannot carry it forces the spill: a handler, a suspension, or a
    /// transfer to an enclosing loop (see `must_spill_across`). Loops and inline calls keep the
    /// prefix on the stack while FixStack saves it at their markers.
    pub(super) fn spills_operand_prefix(&self, e: u32) -> bool {
        let mut visited_finalizers = HashSet::default();
        self.must_spill_across_with(e, &mut visited_finalizers, &mut Vec::new())
    }

    /// Whether an inline call's splice branches: its retained body has a jump, or an inlined
    /// lambda argument's body emits control flow.
    pub(super) fn splice_branches(&self, callee: &Callee, args: &[u32]) -> bool {
        let Callee::Static {
            owner,
            name,
            descriptor,
            inline,
        } = callee
        else {
            return false;
        };
        inline.can_inline()
            && (self.inlined_lambda_branches(args)
                || self
                    .bodies
                    .body(&owner.render(), name, descriptor)
                    .and_then(|b| krusty::jvm::inline::disassemble(&b.code))
                    .is_some_and(|ins| {
                        ins.iter()
                            .any(|i| !matches!(i, krusty::jvm::inline::Insn::Plain { .. }))
                    }))
    }

    fn inlined_lambda_branches(&self, args: &[u32]) -> bool {
        args.iter().any(|&a| {
            matches!(self.ir.expr(a),
                IrExpr::Lambda { inline_body: Some(b), .. } if self.emits_control_flow(*b))
        })
    }

    /// Frame-safe operand sequencing with one representation adapter applied immediately after each
    /// value is pushed. Keeping the adapter inside the shared spill/load loop is essential for
    /// category-changing bridges such as primitive boxing: a wide left operand cannot be repaired
    /// after a right operand has landed above it, and a right operand that cannot carry the stack
    /// still requires both source expressions to be evaluated with an empty one. Consumers supply only the boundary
    /// adapter; evaluation order, frame safety, temporary ownership, and cleanup remain centralized.
    ///
    /// The adapter materializes each operand at its consumer's slot, so a generic call's erased
    /// result reaches it unnarrowed (see [`Self::emit_consumed_operand`]).
    pub(super) fn emit_operands_adapted<F>(
        &mut self,
        default_plan: Option<(u32, &[crate::default_call_operands::DefaultOperandOrigin])>,
        ops: &[u32],
        code: &mut CodeBuilder,
        adapt: F,
    ) where
        F: FnMut(&mut Self, Ty, &mut CodeBuilder),
    {
        self.sequence_operands(default_plan, ops, code, OperandUse::Materialized, adapt);
    }

    /// [`Self::emit_operands_adapted`] for a consumer whose physical slot for each operand is
    /// `slots[i]`, so a reference slot reads an erased scalar result without unboxing it first.
    ///
    /// Every operand must have its slot. A count that disagrees is malformed IR, refused before
    /// anything is pushed rather than emitted against a guessed slot.
    pub(super) fn emit_operands_at_slots<F>(
        &mut self,
        default_plan: Option<(u32, &[crate::default_call_operands::DefaultOperandOrigin])>,
        ops: &[u32],
        slots: &[Ty],
        code: &mut CodeBuilder,
        adapt: F,
    ) -> Result<(), DescriptorArityMismatch>
    where
        F: FnMut(&mut Self, Ty, &mut CodeBuilder),
    {
        DescriptorArityMismatch::check(None, ops.len(), slots.len())?;
        self.sequence_operands(default_plan, ops, code, OperandUse::Slots(slots), adapt);
        Ok(())
    }

    /// Push operands into reference-comparison slots, preserving a box already returned through an
    /// erased generic boundary instead of unboxing and allocating an equivalent replacement box.
    pub(super) fn emit_reference_comparison_operands(
        &mut self,
        ops: &[u32],
        code: &mut CodeBuilder,
    ) {
        // Each side is compared as the `Object` it is.
        let ops = self.slot_operands(ops, KeptSmartCasts::None);
        self.sequence_operands(
            None,
            &ops,
            code,
            OperandUse::ReferenceComparison,
            Self::box_scalar_operand,
        );
    }

    fn sequence_operands<F>(
        &mut self,
        default_plan: Option<(u32, &[crate::default_call_operands::DefaultOperandOrigin])>,
        ops: &[u32],
        code: &mut CodeBuilder,
        operand_use: OperandUse<'_>,
        mut adapt: F,
    ) where
        F: FnMut(&mut Self, Ty, &mut CodeBuilder),
    {
        let mut inside_run = false;
        // Only the operands up to the last one that cannot carry its prefix are held in locals;
        // the ones after it are evaluated onto the stack once the prefix is reloaded, as the
        // reference compiler's stack fixing saves just what is live at the suspension.
        let below = self.operand_base.len();
        let spilled = self.operand_prefix_end(ops, below);
        if let Some(last) = self.last_inlined_invoke(default_plan, ops, spilled, below) {
            let (_, held) =
                self.sequence_operands_across_inlined_invoke(ops, last, operand_use, code, adapt);
            self.release_operand_spills(&held);
            return;
        }
        if spilled > 0 {
            let temps = self.spill_sequenced_operands(&ops[..spilled], operand_use, false, code);
            for (operand_index, (&(slot, t, _), _)) in temps.iter().zip(ops).enumerate() {
                self.mark_synthesized_operand_run(
                    default_plan,
                    operand_index,
                    &mut inside_run,
                    code,
                );
                load(t, slot, code);
                adapt(self, t, code);
            }
            self.release_operand_spills(&temps);
        }
        for (operand_index, &o) in ops.iter().enumerate().skip(spilled) {
            self.mark_synthesized_operand_run(default_plan, operand_index, &mut inside_run, code);
            let source = self.emit_sequenced_operand(o, operand_index, operand_use, code);
            adapt(self, source, code);
        }
    }

    /// The count of leading operands held in locals: up to and including the last one after the
    /// first that cannot carry the operands before it.
    fn operand_prefix_end(&self, ops: &[u32], below: usize) -> usize {
        // An operand pushed before the first one (`below`) is already a prefix held on the stack.
        ops.iter()
            .enumerate()
            .skip(usize::from(below == 0))
            .filter(|&(_, &o)| self.spills_operand_prefix(o))
            .map(|(index, _)| index + 1)
            .next_back()
            .unwrap_or(0)
    }

    /// Whether `value` is a binary operation whose operands are pushed across an inlined invoke.
    pub(super) fn binary_operands_cross_inlined_invoke(&self, value: u32, below: usize) -> bool {
        let IrExpr::PrimitiveBinOp { lhs, rhs, .. } = *self.ir.expr(value) else {
            return false;
        };
        let ops = [lhs, rhs];
        let spilled = self.operand_prefix_end(&ops, below);
        self.last_inlined_invoke(None, &ops, spilled, below)
            .is_some()
    }

    /// The last spilled operand when it is an invoke of an inline lambda parameter in a body kept
    /// for inlining, or reads one's result through a cast, and a prefix of operands is held below
    /// it.
    fn last_inlined_invoke(
        &self,
        default_plan: Option<(u32, &[crate::default_call_operands::DefaultOperandOrigin])>,
        ops: &[u32],
        spilled: usize,
        below: usize,
    ) -> Option<LastInvoke> {
        if default_plan.is_some() || spilled + below < 2 {
            return None;
        }
        let last = ops[spilled - 1];
        match self.inlined_invoke_scalar(last) {
            Some(scalar) => Some(LastInvoke::Scalar(scalar)),
            None => self.inlined_invoke_within(last).map(LastInvoke::Within),
        }
    }

    /// The invoke of an inline lambda parameter that `e` reads the result of through casts and
    /// coercions alone, such as a value class's `unbox-impl` of the cast result.
    fn inlined_invoke_within(&self, e: u32) -> Option<u32> {
        let mut current = e;
        loop {
            if self.is_inlined_invoke(current) {
                return Some(current);
            }
            current = match self.ir.expr(current) {
                IrExpr::TypeOp { arg, .. } => *arg,
                IrExpr::Call {
                    dispatch_receiver: Some(receiver),
                    args,
                    ..
                } if args.is_empty() => *receiver,
                _ => return None,
            };
        }
    }

    /// The scalar type of `value` when it is an invoke of an inline lambda parameter in a body kept
    /// for inlining: the caller's lambda body may suspend, so the result stays the `Object` it
    /// returns until the operands saved below it are loaded back.
    pub(super) fn inlined_invoke_scalar(&self, value: u32) -> Option<Ty> {
        let scalar = ir_ty_to_jvm(&self.value_ty(value));
        (scalar.is_jvm_scalar() && self.is_inlined_invoke(self.without_implicit_coercions(value)))
            .then_some(scalar)
    }

    /// Run the inlined invoke `value` and hold its result as the `Object` it returns.
    pub(super) fn spill_erased_invoke_result(
        &mut self,
        value: u32,
        code: &mut CodeBuilder,
    ) -> (u16, Ty, TemporaryLease) {
        let result = self.without_implicit_coercions(value);
        self.emit_erased_suspension(value, code);
        self.spill_operand(result, Ty::obj("java/lang/Object"), code)
    }

    /// Load the erased result held by [`Self::spill_erased_invoke_result`], narrowed to the type
    /// the invoke has: unboxed for a scalar, cast for a reference. Answers that type.
    pub(super) fn load_narrowed_invoke_result(
        &mut self,
        value: u32,
        held: (u16, Ty, TemporaryLease),
        code: &mut CodeBuilder,
    ) -> Ty {
        match self.inlined_invoke_scalar(value) {
            Some(scalar) => {
                let semantic = self.value_ty(value);
                self.load_unboxed_invoke_result(semantic, held, scalar, code);
                scalar
            }
            None => {
                load(held.1, held.0, code);
                let ty = self.value_ty(value);
                self.narrow_on_stack(held.1, ty, code);
                ty
            }
        }
    }

    /// Load the erased result held by [`Self::spill_erased_invoke_result`] and unbox it to `scalar`.
    pub(super) fn load_unboxed_invoke_result(
        &mut self,
        semantic: Ty,
        held: (u16, Ty, TemporaryLease),
        scalar: Ty,
        code: &mut CodeBuilder,
    ) {
        load(held.1, held.0, code);
        // The semantic result picks the accessor: an unsigned box is not a `Number`.
        unbox_prim_from(
            self.cw,
            code,
            held.1,
            semantic_scalar_adapter(semantic, scalar),
        );
    }

    /// Decide how a property write holds its receiver and value, and save what must be saved.
    ///
    /// A value that cannot carry the operand stack (a handler, suspension, or loop transfer) spills
    /// BOTH operands in source order (receiver, then value) and reloads them: spilling only the
    /// value would reverse observable side effects. An ordinary branchy value keeps the receiver on
    /// the stack, as kotlinc does. A value whose operands are pushed across an inlined invoke leaves
    /// the receiver beneath them: it is saved with them as the invoke is reached. An inlined invoke
    /// as the value is held as the `Object` it returns, unboxed once the receiver is loaded back.
    pub(super) fn plan_property_write_operands(
        &mut self,
        receiver: Option<u32>,
        takes_receiver: bool,
        value: u32,
        code: &mut CodeBuilder,
    ) -> PropertyWriteOperands {
        let erased_scalar = self.inlined_invoke_scalar(value);
        let receiver_below = takes_receiver
            && erased_scalar.is_none()
            && self.binary_operands_cross_inlined_invoke(value, usize::from(takes_receiver));
        let spilled = if takes_receiver && !receiver_below && self.spills_operand_prefix(value) {
            let receiver = receiver.expect("instance property writes have a dispatch receiver");
            Some(if erased_scalar.is_some() {
                let mut temps = self.spill_to_temps(&[receiver], code);
                temps.push(self.spill_erased_invoke_result(value, code));
                temps
            } else {
                self.spill_to_temps(&[receiver, value], code)
            })
        } else {
            None
        };
        PropertyWriteOperands {
            erased_scalar,
            receiver_below,
            spilled,
        }
    }

    /// Sequence operands whose last spilled one invokes an inline lambda the caller replaces. The
    /// operands below it are pushed first and saved top-first as the invoke is reached, and its
    /// result is held as the `Object` it returns: the caller's lambda body may suspend, so the
    /// result is unboxed only after the saved operands are loaded back, as kotlinc does.
    fn sequence_operands_across_inlined_invoke<F>(
        &mut self,
        ops: &[u32],
        last: LastInvoke,
        operand_use: OperandUse<'_>,
        code: &mut CodeBuilder,
        mut adapt: F,
    ) -> (Vec<Ty>, Vec<(u16, Ty, TemporaryLease)>)
    where
        F: FnMut(&mut Self, Ty, &mut CodeBuilder),
    {
        let mut pushed = Vec::with_capacity(ops.len());
        let invoke = ops.len().min(
            ops.iter()
                .rposition(|&o| self.spills_operand_prefix(o))
                .map_or(0, |i| i + 1),
        ) - 1;
        let base = std::mem::take(&mut self.operand_base);
        let mut prefix_types: Vec<Ty> = base.clone();
        for (index, &o) in ops[..invoke].iter().enumerate() {
            self.operand_base = prefix_types.clone();
            // An earlier invoke below the last is reached the same way: what is pushed is saved
            // top-first, and loaded back with the invoke's result narrowed to its own type, to be
            // saved again at the next one.
            let source = if !prefix_types.is_empty()
                && self.spills_operand_prefix(o)
                && self.is_inlined_invoke(self.without_implicit_coercions(o))
            {
                let held = self.spill_pushed_operands(&prefix_types, code);
                let raw = self.spill_erased_invoke_result(o, code);
                for &(slot, t, _) in &held {
                    load(t, slot, code);
                }
                let result = self.load_narrowed_invoke_result(o, raw, code);
                let mut leases = held;
                leases.push(raw);
                self.release_operand_spills(&leases);
                result
            } else {
                self.emit_sequenced_operand(o, index, operand_use, code)
            };
            self.operand_base.clear();
            prefix_types.push(source);
        }
        let mut temps = self.spill_pushed_operands(&prefix_types, code);
        let call = match last {
            LastInvoke::Scalar(_) => self.without_implicit_coercions(ops[invoke]),
            LastInvoke::Within(call) => call,
        };
        let erased = Ty::obj("java/lang/Object");
        self.emit_erased_suspension(call, code);
        temps.push(self.spill_operand(call, erased, code));
        for (position, &(slot, t, _)) in temps[..base.len() + invoke].iter().enumerate() {
            load(t, slot, code);
            if position >= base.len() {
                adapt(self, t, code);
                pushed.push(t);
            }
        }
        match last {
            LastInvoke::Scalar(scalar) => {
                load(erased, temps[base.len() + invoke].0, code);
                // The semantic result picks the accessor: an unsigned box is not a `Number`.
                let semantic = self.value_ty(ops[invoke]);
                unbox_prim_from(
                    self.cw,
                    code,
                    erased,
                    semantic_scalar_adapter(semantic, scalar),
                );
                adapt(self, scalar, code);
                pushed.push(scalar);
            }
            LastInvoke::Within(call) => {
                // The operand reads the held result where it would have read the invoke's.
                self.held_invoke_results
                    .insert(call, (temps[base.len() + invoke].0, erased));
                let source = self.emit_sequenced_operand(ops[invoke], invoke, operand_use, code);
                self.held_invoke_results.remove(&call);
                adapt(self, source, code);
                pushed.push(source);
            }
        }
        for (index, &o) in ops.iter().enumerate().skip(invoke + 1) {
            let source = self.emit_sequenced_operand(o, index, operand_use, code);
            adapt(self, source, code);
            pushed.push(source);
        }
        (pushed, temps)
    }

    /// Evaluate `ops` into fresh temporaries, in order, each emitted against its consumer's
    /// physical slot `slots[i]` as [`Self::emit_operands_at_slots`] would push it. For a consumer
    /// that must evaluate its operands on a clean stack before it can place them (a construction's
    /// `new; dup`); the caller loads, adapts, and releases them with
    /// [`Self::release_operand_spills`]. The same arity contract: a missing slot is refused before
    /// anything is evaluated.
    pub(super) fn spill_operands_at_slots(
        &mut self,
        ops: &[u32],
        slots: &[Ty],
        in_place: bool,
        code: &mut CodeBuilder,
    ) -> Result<Vec<(u16, Ty, TemporaryLease)>, DescriptorArityMismatch> {
        DescriptorArityMismatch::check(None, ops.len(), slots.len())?;
        Ok(self.spill_sequenced_operands(ops, OperandUse::Slots(slots), in_place, code))
    }

    fn spill_sequenced_operands(
        &mut self,
        ops: &[u32],
        operand_use: OperandUse<'_>,
        in_place: bool,
        code: &mut CodeBuilder,
    ) -> Vec<(u16, Ty, TemporaryLease)> {
        if !in_place {
            let below = self.operand_base.len();
            let spilled = self.operand_prefix_end(ops, below);
            if let Some(last) = self.last_inlined_invoke(None, ops, spilled, below) {
                // The operands are pushed across the invoke as a call's are, then all saved with
                // the top of the stack first.
                let (types, held) = self.sequence_operands_across_inlined_invoke(
                    ops,
                    last,
                    operand_use,
                    code,
                    |_, _, _| {},
                );
                let temps = self.spill_pushed_operands_top_first(&types, code);
                self.release_operand_spills(&held);
                return temps;
            }
        }
        ops.iter()
            .enumerate()
            .map(|(operand_index, &o)| {
                let source = if in_place {
                    self.with_inline_operand_lines(o, |emitter| {
                        emitter.emit_sequenced_operand(o, operand_index, operand_use, code)
                    })
                } else {
                    self.emit_sequenced_operand(o, operand_index, operand_use, code)
                };
                self.spill_operand(o, source, code)
            })
            .collect()
    }

    /// Emit one operand of a sequence, answering the stack type its adapter or spill receives.
    fn emit_sequenced_operand(
        &mut self,
        o: u32,
        operand_index: usize,
        operand_use: OperandUse<'_>,
        code: &mut CodeBuilder,
    ) -> Ty {
        match operand_use {
            OperandUse::Materialized => self.emit_consumed_operand(o, code),
            OperandUse::Slots(slots) => self.emit_slot_operand(o, slots[operand_index], code),
            OperandUse::ReferenceComparison => match self.erased_scalar_result(o) {
                Some((source, slot)) => {
                    self.emit_value(source, code);
                    slot
                }
                None => {
                    if let Some(boxed) = self.emit_boxed_scalar_read(o, code) {
                        boxed
                    } else {
                        match *self.ir.expr(o) {
                            IrExpr::RefGet { holder, elem }
                                if ir_ty_to_jvm(&elem).is_reference() =>
                            {
                                self.emit_shared_cell_read(holder, elem, false, code)
                            }
                            // A wide function's `invoke` result is compared as the wrapper it returned.
                            IrExpr::InvokeFunction { .. }
                                if self.wide_function_invocation_result(o) =>
                            {
                                self.erased_results.insert(o);
                                self.emit_value(o, code);
                                self.erased_results.remove(&o);
                                Ty::obj("java/lang/Object")
                            }
                            _ => self.emit_consumed_operand(o, code),
                        }
                    }
                }
            },
            OperandUse::AsEmitted => {
                self.emit_value(o, code);
                self.value_ty(o)
            }
        }
    }

    /// Adapter for an operand that must occupy an erased/reference comparison slot. Reference values
    /// are already in the required representation; [`box_prim_free`] changes only JVM scalars.
    pub(super) fn box_scalar_operand(&mut self, ty: Ty, code: &mut CodeBuilder) {
        box_prim_free(self.cw, code, ty);
    }

    /// Push the two operands of a referential `===`/`!==` that compares object refs, BOXING whichever
    /// side is a primitive right where it lands — kotlinc's shape for a mixed pair (`aload_0; iload_1;
    /// Integer.valueOf; if_acmpne`), which it accepts with only an "identity equality … can be unstable
    /// because of implicit boxing" warning. Boxing has to happen per operand rather than once at the
    /// end: a `Long`/`Double` left operand occupies two stack words, so a boxed right operand cannot be
    /// swapped past it. The shared adapted-operand path owns evaluation order, frame-aware spilling,
    /// and temporary cleanup; identity supplies only the primitive-to-reference adapter.
    pub(super) fn emit_identity_operands(&mut self, lhs: u32, rhs: u32, code: &mut CodeBuilder) {
        self.emit_reference_comparison_operands(&[lhs, rhs], code);
    }

    /// Preserve a completed left operand across a branchy right operand. This is safe when the
    /// right side does not suspend or transfer to an enclosing loop (`must_spill_across`).
    /// Ordinary inline branches and `try`/`catch` stack markers preserve the prefix through
    /// FixStack and final-body dataflow, avoiding artificial pre-spill locals.
    pub(super) fn emit_binary_operands_with_live_prefix(
        &mut self,
        lhs: u32,
        rhs: u32,
        code: &mut CodeBuilder,
    ) {
        if self.emits_control_flow(rhs) && !self.must_spill_across(rhs) {
            self.emit_value(lhs, code);
            self.emit_value(rhs, code);
        } else {
            self.emit_operands(&[lhs, rhs], code);
        }
    }
}

/// How a property write holds its receiver and value, from
/// [`Emitter::plan_property_write_operands`].
pub(super) struct PropertyWriteOperands {
    /// The scalar type of a value that is an inlined invoke, held as an `Object`.
    pub(super) erased_scalar: Option<Ty>,
    /// The receiver stays on the stack beneath the operands pushed across an inlined invoke.
    pub(super) receiver_below: bool,
    /// The receiver (and value) saved in temporaries, when the value cannot carry the stack.
    pub(super) spilled: Option<Vec<(u16, Ty, TemporaryLease)>>,
}
