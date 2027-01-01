//! The call-operand/descriptor contract: pushing a selected call's operands in the exact shape its
//! physical JVM descriptor declares.
//!
//! A selected, type-checked call whose argument vector disagrees with the descriptor it was realized
//! against is a defect upstream of emission — a provider normalization or checked-call realization
//! that rewrote one side without the other. Emission cannot repair it and must not guess: choosing
//! either side would write a method whose operand stack does not match its own invocation.
//!
//! So the contract is a typed refusal. Every entry point checks arity BEFORE pushing anything and
//! returns [`DescriptorArityMismatch`] instead, leaving the operand stack untouched; each caller is
//! then obliged to abandon the whole call — never to emit the `invoke*` that would follow — and to
//! leave its own arm stack-correct via [`Emitter::bail_descriptor_arity`].

use super::operand_stack::KeptSmartCasts;
use super::*;

/// Map a physical descriptor operand back to the selected call's checked argument vector. A
/// retained receiver can lead the JVM operand list without belonging to that vector.
fn call_argument_index(
    physical_index: usize,
    leading_non_argument_operands: usize,
) -> Option<usize> {
    physical_index.checked_sub(leading_non_argument_operands)
}

/// A selected call whose checked argument vector disagrees with its physical descriptor.
///
/// Carried rather than reported at the point of detection: the operand helpers do not know whether
/// they are inside a speculative inline splice (where the right answer is to abandon the splice and
/// let the real call stand) or on the committed emission path.
#[derive(Debug, Clone)]
pub(super) struct DescriptorArityMismatch {
    /// The exact realized JVM callable, when the site knows it. Absent for descriptor-only operand
    /// pushes. The descriptor is part of the identity: owner and member alone do not distinguish
    /// overloads.
    pub(super) target: Option<JvmCallableIdentity>,
    /// Operands the checked call supplied.
    pub(super) supplied: usize,
    /// Parameters the physical descriptor declares.
    pub(super) physical: usize,
}

/// The already-realized JVM callable whose virtual operands are being pushed.
///
/// Callers pass this directly from the selected call representation. The operand contract never
/// looks a declaration up again or derives identity from a source spelling.
#[derive(Clone, Copy)]
pub(super) struct VirtualCallTarget<'a> {
    pub(super) owner: &'a str,
    pub(super) name: &'a str,
    pub(super) descriptor: &'a str,
}

#[derive(Debug, Clone)]
pub(super) struct JvmCallableIdentity {
    owner: String,
    name: String,
    descriptor: String,
}

impl std::fmt::Display for JvmCallableIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}{}", self.owner, self.name, self.descriptor)
    }
}

impl DescriptorArityMismatch {
    pub(super) fn check(
        target: Option<VirtualCallTarget<'_>>,
        supplied: usize,
        physical: usize,
    ) -> Result<(), Self> {
        if supplied == physical {
            return Ok(());
        }
        Err(Self {
            target: target.map(|target| JvmCallableIdentity {
                owner: target.owner.to_string(),
                name: target.name.to_string(),
                descriptor: target.descriptor.to_string(),
            }),
            supplied,
            physical,
        })
    }
}

impl Emitter<'_> {
    pub(super) fn default_operand_origins(
        &self,
        call: u32,
        operands: &[u32],
        required: bool,
    ) -> Vec<crate::default_call_operands::DefaultOperandOrigin> {
        if let Some(plan) = self.default_call_operands.matching(call, operands) {
            return plan.iter().map(|operand| operand.origin).collect();
        }
        if required || self.default_call_operands.contains(call) {
            self.run.set_emit_error(format!(
                "default call operand plan does not match expression {call}"
            ));
        }
        vec![crate::default_call_operands::DefaultOperandOrigin::Supplied; operands.len()]
    }

    /// Where a non-virtual call to an interface member must go under `-jvm-default=disable`.
    ///
    /// `super.f()` and a call to a private interface member both push the receiver first and then
    /// `invokespecial` the interface. Under `disable` the interface holds no body, so the call has to
    /// become `invokestatic <Iface>$DefaultImpls.f(LIface;…)` — the receiver already on the stack is
    /// exactly the holder static's parameter 0. Returns `None` when the call should stay as it is.
    pub(super) fn holder_call(
        &self,
        owner: &str,
        descriptor: &str,
        current_source_body: bool,
    ) -> Option<(String, String)> {
        if self.jvm_default != JvmDefaultMode::Disable || !current_source_body {
            return None;
        }
        let holder_descriptor = descriptor
            .strip_prefix('(')
            .map(|rest| format!("(L{owner};{rest}"))?;
        Some((format!("{owner}$DefaultImpls"), holder_descriptor))
    }

    /// A static call's operands when common IR keeps its dispatch receiver apart from its
    /// arguments, receiver first. kotlinc passes a dispatch receiver at its own class and never
    /// widens it to the holder parameter's supertype: `super.f()` realized as the legacy
    /// `I$DefaultImpls.f(LI;)` loads `this` with no `checkcast`. Only an erased `Object` narrows.
    pub(super) fn receiver_operands(
        &self,
        receiver: u32,
        args: &[u32],
        physical: &mut [Ty],
    ) -> Vec<u32> {
        let source = self.value_ty(receiver);
        if source.is_reference()
            && physical[0].is_reference()
            && !super::jvm_is_erased_top(super::ir_ty_to_jvm(&source))
        {
            physical[0] = source;
        }
        std::iter::once(receiver)
            .chain(args.iter().copied())
            .collect()
    }

    /// Abandon a call whose operands cannot be pushed, leaving the current arm stack-correct.
    ///
    /// The caller must `return` immediately afterwards without emitting its `invoke*`. `ret` is the
    /// value the abandoned arm was going to leave behind: a typed zero stands in for it so the now
    /// unreachable code that follows still assembles and the class still passes the verifier's
    /// structural checks before the file is skipped.
    pub(super) fn bail_descriptor_arity(
        &mut self,
        mismatch: &DescriptorArityMismatch,
        ret: Ty,
        code: &mut CodeBuilder,
    ) {
        krusty::trace_compiler!(
            "emit",
            "descriptor arity mismatch{} ({} operands vs {} params)",
            mismatch
                .target
                .as_ref()
                .map(|target| format!(" for {target}"))
                .unwrap_or_default(),
            mismatch.supplied,
            mismatch.physical,
        );
        self.run.set_inline_bail("call arity mismatch");
        if ret != Ty::Unit {
            push_zero(ret, code, self.cw);
        }
    }
}

impl Emitter<'_> {
    /// Operands redirected through a protected synthetic accessor. A generic declaration boundary
    /// may already have wrapped a concrete scalar in an `ImplicitCoercion` to its erased reference
    /// parameter. The accessor is specialized to the selected call-site shape, so consume that
    /// exact wrapper and let the accessor perform the one erased adaptation internally.
    pub(super) fn emit_source_access_bridge_operands(
        &mut self,
        ops: &[u32],
        physical: &[Ty],
        code: &mut CodeBuilder,
    ) -> Result<(), DescriptorArityMismatch> {
        DescriptorArityMismatch::check(None, ops.len(), physical.len())?;
        let ops = ops
            .iter()
            .zip(physical)
            .map(|(&expression, &target)| match self.ir.expr(expression) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if target.is_jvm_scalar()
                    && type_operand.is_reference()
                    && self.value_ty(*arg).is_jvm_scalar() =>
                {
                    *arg
                }
                _ => expression,
            })
            .collect::<Vec<_>>();
        let mut index = 0usize;
        self.emit_operands_adapted(None, &ops, code, |this, source, code| {
            let target = physical[index];
            index += 1;
            this.coerce_reference_on_stack(source, target, code);
        });
        Ok(())
    }

    /// Operands of a call to a function this module declares. Lowering already realized every
    /// representation change its checked arguments need, so each reference operand is only
    /// materialized at its parameter's type, the cast kotlinc writes for an upcast.
    pub(super) fn emit_source_call_operands(
        &mut self,
        call: u32,
        leading_non_argument_operands: usize,
        ops: &[u32],
        physical: &[Ty],
        code: &mut CodeBuilder,
    ) -> Result<(), DescriptorArityMismatch> {
        DescriptorArityMismatch::check(None, ops.len(), physical.len())?;
        let ops = self.slot_operands(
            ops,
            KeptSmartCasts::CallReceivers {
                call,
                leading: leading_non_argument_operands,
            },
        );
        let ops = self.boxed_scalar_arguments(&ops, leading_non_argument_operands);
        // A boxed inlined value reaches a reference parameter as the box its slot holds, as it
        // reaches any other reference consumer: kotlinc's inlined body reads the parameter's erased
        // slot and passes it on.
        let boxed_reads = ops
            .iter()
            .zip(physical)
            .filter(|(_, target)| !target.is_jvm_scalar())
            .filter_map(|(&operand, _)| self.boxed_scalar_value_read(operand))
            .collect::<Vec<_>>();
        let boxed_reads = boxed_reads
            .into_iter()
            .filter(|&read| self.boxed_scalar_reads.insert(read))
            .collect::<Vec<_>>();
        let mut index = 0usize;
        self.emit_operands_at_slots(None, &ops, physical, code, |this, source, code| {
            let parameter_index = index;
            let operand = ops[index];
            let target = physical[index];
            index += 1;
            let is_continuation = parameter_index
                .checked_sub(leading_non_argument_operands)
                .is_some_and(|argument_index| {
                    this.default_call_operands
                        .is_continuation(call, argument_index)
                });
            if !is_continuation {
                let declared = parameter_index
                    .checked_sub(leading_non_argument_operands)
                    .and_then(|argument_index| {
                        this.ir
                            .call_declared_params
                            .get(&call)?
                            .get(argument_index)
                            .copied()
                    });
                let target_jvm = ir_ty_to_jvm(&target);
                // `source` is already the verifier-visible stack type; only a `Nothing` operand has
                // none, and its declared JVM type is `Void`. Erasing any other source again would
                // turn a value-class box into its carrier.
                let source_jvm = if source == Ty::Nothing {
                    krusty::jvm::method_descriptors::jvm_declared_ty(&source)
                } else {
                    source
                };
                if source_jvm.is_jvm_scalar() && target_jvm.is_reference() {
                    this.box_scalar_as_reference(source_jvm, source_jvm, target, code);
                } else if source_jvm.is_reference() && target_jvm.is_jvm_scalar() && !code.is_dead()
                {
                    this.adapt_physical_operand(
                        source_jvm,
                        declared.unwrap_or(target),
                        declared,
                        target,
                        code,
                    );
                } else {
                    this.coerce_declared_reference(source_jvm, declared, target, code);
                    this.cast_asserted_array(operand, source_jvm, target, code);
                }
            }
        })?;
        for read in boxed_reads {
            self.boxed_scalar_reads.remove(&read);
        }
        Ok(())
    }

    /// `ops` with each call argument (those after the `leading` receivers) that only boxes a scalar
    /// for a reference slot replaced by the scalar itself, which the call's adapter then boxes and
    /// coerces at the callee's own slot (see [`Self::boxed_scalar_argument`]).
    fn boxed_scalar_arguments(&self, ops: &[u32], leading: usize) -> Vec<u32> {
        // Operands evaluated into temporaries first are boxed where kotlinc boxes them, before the
        // spill, so each keeps its own boxing coercion.
        if ops
            .iter()
            .skip(1)
            .any(|&operand| self.spills_operand_prefix(operand))
        {
            return ops.to_vec();
        }
        ops.iter()
            .enumerate()
            .map(|(index, &operand)| {
                if index < leading {
                    operand
                } else {
                    self.boxed_scalar_argument(operand).unwrap_or(operand)
                }
            })
            .collect()
    }

    /// The same representation boundary for a source `$default` stub. Unlike an ordinary source
    /// call, default realization has inserted placeholders, mask words, and the marker into `ops`;
    /// preserve their recorded line ownership while materializing every operand at the stub's
    /// already-realized parameter type.
    /// A call whose line the checker generated starts it at its first operand's cast to the
    /// selected owner when that operand is a read with no line of its own: kotlinc enters the
    /// line there, between the read's own narrowing and the upcast that follows it.
    fn mark_generated_call_line_before_receiver_cast(
        &mut self,
        call: u32,
        receiver: u32,
        source: Ty,
        target: Ty,
        code: &mut CodeBuilder,
    ) {
        if self.ir.dispatch_line(call).is_some()
            && self.ir.source_line(receiver).is_none()
            && source.is_reference()
            && target.is_reference()
            && !krusty::jvm::names::same_type_descriptor(source, target)
        {
            self.mark_dispatch_line(call, code);
        }
    }

    pub(super) fn emit_source_default_call_operands(
        &mut self,
        call: u32,
        ops: &[u32],
        physical: &[Ty],
        code: &mut CodeBuilder,
    ) -> Result<(), DescriptorArityMismatch> {
        DescriptorArityMismatch::check(None, ops.len(), physical.len())?;
        let origins = self.default_operand_origins(call, ops, true);
        // A `$default` stub's receiver is an ordinary parameter, materialized at its type.
        let ops = self.slot_operands(ops, KeptSmartCasts::CallReceivers { call, leading: 0 });
        let mut index = 0usize;
        self.emit_operands_adapted(Some((call, &origins)), &ops, code, |this, source, code| {
            let parameter_index = index;
            let target = physical[index];
            index += 1;
            if !this
                .default_call_operands
                .is_continuation(call, parameter_index)
            {
                if parameter_index == 0 {
                    this.mark_generated_call_line_before_receiver_cast(
                        call, ops[0], source, target, code,
                    );
                }
                this.coerce_reference_on_stack(source, target, code);
                // A primitive-bounded type parameter is a primitive on the real method and the JDK
                // wrapper on `$default`. A supplied argument, and the primitive-zero placeholder,
                // are still the primitive here.
                super::method_defaults::emit_primitive_box_if_needed(
                    this.cw,
                    ir_ty_to_jvm(&source),
                    target,
                    code,
                );
            }
        });
        Ok(())
    }

    /// Put `call`'s line in effect if the operand at `position` opens a run of operands the CALL
    /// synthesized. The plan comes from the backend pass that realized them; nothing here decides
    /// from an operand's shape whether it was written or invented.
    pub(super) fn mark_synthesized_operand_run(
        &mut self,
        call: Option<(u32, &[crate::default_call_operands::DefaultOperandOrigin])>,
        operand_index: usize,
        inside_run: &mut bool,
        code: &mut CodeBuilder,
    ) {
        let Some((call, origins)) = call else {
            return;
        };
        let synthesized = origins.get(operand_index).is_some_and(|origin| {
            *origin == crate::default_call_operands::DefaultOperandOrigin::Synthesized
        });
        self.mark_synthesized_run_start(call, synthesized, inside_run, code);
    }

    /// The same rule for a call whose synthesized operands emission realizes itself — a defaulted
    /// CONSTRUCTOR, whose placeholders, mask words and marker are pushed directly rather than
    /// entered into the operand vector as expressions.
    pub(super) fn mark_synthesized_run_start(
        &mut self,
        call: u32,
        synthesized: bool,
        inside_run: &mut bool,
        code: &mut CodeBuilder,
    ) {
        if synthesized && !*inside_run {
            self.mark_dispatch_line(call, code);
        }
        *inside_run = synthesized;
    }

    /// Emit an already-selected descriptor call without losing checked argument provenance.
    /// `leading_non_argument_operands` covers a receiver retained separately by common IR but
    /// prepended to a static JVM invocation; it is never inferred from descriptor shape here.
    pub(super) fn emit_call_descriptor_operands(
        &mut self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        ops: &[u32],
        physical: &[Ty],
        code: &mut CodeBuilder,
    ) -> Result<(), DescriptorArityMismatch> {
        DescriptorArityMismatch::check(None, ops.len(), physical.len())?;
        let mut index = 0usize;
        // The call owns any operand a default-argument realization synthesized for it, so its own
        // line goes back into effect at the start of each such run.
        let origins = self.default_operand_origins(call_expression, ops, false);
        let ops = &self.slot_operands(
            ops,
            KeptSmartCasts::CallReceivers {
                call: call_expression,
                leading: leading_non_argument_operands,
            },
        );
        let ops = &self.boxed_scalar_arguments(ops, leading_non_argument_operands);
        self.emit_operands_at_slots(
            Some((call_expression, &origins)),
            ops,
            physical,
            code,
            |this, source, code| {
                let physical_index = index;
                let expression = ops[physical_index];
                let target = physical[physical_index];
                index += 1;
                if physical_index == 0 {
                    this.mark_generated_call_line_before_receiver_cast(
                        call_expression,
                        expression,
                        source,
                        target,
                        code,
                    );
                }
                if let Some(argument_index) =
                    call_argument_index(physical_index, leading_non_argument_operands)
                {
                    this.adapt_physical_call_operand_for(
                        call_expression,
                        argument_index,
                        expression,
                        source,
                        target,
                        code,
                    );
                } else {
                    // A retained dispatch/extension receiver is a physical JVM operand, but not an
                    // entry in the call's checked argument vector. Materialize it at the selected
                    // descriptor slot without shifting argument-owned provenance onto it.
                    this.adapt_physical_operand_for(expression, source, target, code);
                }
            },
        )
    }

    pub(super) fn emit_descriptor_virtual_operands(
        &mut self,
        call_expression: u32,
        target: VirtualCallTarget<'_>,
        receiver: u32,
        args: &[u32],
        physical_params: &[Ty],
        code: &mut CodeBuilder,
    ) -> Result<(), DescriptorArityMismatch> {
        let owner = target.owner;
        DescriptorArityMismatch::check(Some(target), args.len(), physical_params.len())?;
        let mut ops = Vec::with_capacity(args.len() + 1);
        ops.push(receiver);
        ops.extend(args.iter().copied());
        let mut physical = Vec::with_capacity(physical_params.len() + 1);
        let owner_ty = Ty::obj(owner);
        physical.push(if owner_ty.scalar_value_repr().is_some() {
            Ty::nullable(owner_ty)
        } else {
            owner_ty
        });
        physical.extend_from_slice(physical_params);
        // An upcast to the member's declaring class over an erased generic result changes nothing
        // the JVM sees; that result narrows once, to the class the call names.
        if let Some(erased) = self.erased_dispatch_receiver(receiver) {
            ops[0] = erased;
        }
        // An `Object` member (`hashCode`, `toString`) takes any reference as its receiver, so a
        // smart cast of that receiver writes no cast. A receiver the declaration itself narrows,
        // such as an enhanced Java result, keeps its cast.
        let smart_cast_object_receiver = owner_ty == Ty::obj("java/lang/Object")
            && matches!(
                self.ir.expr(ops[0]),
                IrExpr::TypeOp {
                    flow_proven: true,
                    ..
                }
            );
        let kept = if smart_cast_object_receiver {
            KeptSmartCasts::None
        } else {
            KeptSmartCasts::CallReceivers {
                call: call_expression,
                leading: 1,
            }
        };
        let ops = self.slot_operands(&ops, kept);
        let ops = self.boxed_scalar_arguments(&ops, 1);
        let mut index = 0usize;
        self.emit_operands_at_slots(None, &ops, &physical, code, |this, source, code| {
            let operand = ops[index];
            let target = physical[index];
            if index == 0 {
                // A dispatch receiver is materialized at the class the call names only out of an
                // erased `Object`: kotlinc names the receiver's own class, so it never widens one,
                // and an `invokespecial` must see the current class, not the interface it calls. A
                // generated callable-reference value is the exception: kotlinc's StackValue
                // boundary coerces its concrete carrier to the selected reflection interface
                // before `invokeinterface`. The IR class identity supplies that fact; the spelling
                // does not. A generic call's result still in its declaration's erased bound
                // (`T : Throwable` read as `Throwable`) is not the receiver's own class yet:
                // kotlinc coerces it to the substituted type the call names.
                // A generic or widened overridden call's result still in its declaration's slot
                // (`T : Throwable` read as `Throwable`, or `Wide.make(): CharSequence` read as
                // `String`) is not the receiver's own class yet: kotlinc coerces it to the
                // substituted or declared type the call names.
                let callable_reference = this.property_ref_class_and_captures(operand).is_some()
                    || this.function_ref_class_and_captures(operand).is_some();
                let annotation_implementation =
                    this.annotation_implementation_interface(source).is_some();
                let erased_bound = matches!(
                    this.erased_reference_result(operand),
                    Some(
                        super::operand_representation::ErasedResult::Coerced { .. }
                            | super::operand_representation::ErasedResult::OverriddenCall { .. }
                            | super::operand_representation::ErasedResult::BlockValue {
                                inner: super::operand_representation::ErasedBlockValue::Coerced { .. }
                                    | super::operand_representation::ErasedBlockValue::OverriddenCall { .. },
                                ..
                            }
                    )
                );
                // A type parameter's value erased to another bound than the one the member was
                // selected through is cast to the class the call names, as kotlinc does.
                let bound_view = this
                    .bound_receiver_slot(operand, krusty::types::type_name(owner))
                    .is_some();
                // An enum-entry subclass is realized physically on `this` / `this$0` / captures,
                // while virtual calls naming the declaring enum class expect a `checkcast` to that
                // enum (unlike `invokespecial` super calls, which keep the concrete `this`).
                let is_special = matches!(
                    this.ir.expr(call_expression),
                    krusty::ir::IrExpr::Call { callee, .. }
                        if matches!(&**callee, krusty::ir::Callee::Special { .. })
                );
                let enum_entry_receiver = !is_special
                    && source
                        .non_null()
                        .obj_internal()
                        .and_then(|name| this.ir.class_id_by_name(name))
                        .is_some_and(|class| this.ir.classes[class as usize].is_enum_entry);
                let target = if !callable_reference
                    && !annotation_implementation
                    && !erased_bound
                    && !bound_view
                    && !enum_entry_receiver
                    && source.is_reference()
                    && !super::jvm_is_erased_top(super::ir_ty_to_jvm(&source))
                {
                    source
                } else {
                    target
                };
                this.adapt_physical_operand_for(operand, source, target, code);
                this.coerce_array_dispatch_receiver(source, code);
            } else {
                this.adapt_physical_call_operand_for(
                    call_expression,
                    index - 1,
                    operand,
                    source,
                    target,
                    code,
                );
            }
            index += 1;
        })
    }
}

/// The contract's own refusals, one per callee form that reaches it.
///
/// Reaching a mismatch needs malformed IR — a valid Kotlin source cannot produce one — so these
/// build the IR directly. Each asserts BOTH halves of the contract: the stable bail category, and
/// that no class file is produced, which is what proves the `invoke*` was abandoned rather than
/// emitted against operands that were never pushed.
#[cfg(test)]
mod tests {
    use super::{call_argument_index, DescriptorArityMismatch, VirtualCallTarget};
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{Callee, IrConst, IrExpr, IrFile, IrFunction};
    use krusty::types::Ty;

    #[test]
    fn a_retained_receiver_does_not_shift_argument_owned_continuation_provenance() {
        let mut provenance = crate::default_call_operands::DefaultCallOperands::default();
        assert!(provenance.record_continuation(7, 1));

        let receiver = call_argument_index(0, 1);
        let first_argument = call_argument_index(1, 1);
        let continuation = call_argument_index(2, 1);
        assert_eq!(receiver, None);
        assert_eq!(first_argument, Some(0));
        assert_eq!(continuation, Some(1));
        assert!(!first_argument.is_some_and(|index| provenance.is_continuation(7, index)));
        assert!(continuation.is_some_and(|index| provenance.is_continuation(7, index)));
    }

    #[test]
    fn arity_mismatch_keeps_the_exact_realized_callable() {
        let mismatch = DescriptorArityMismatch::check(
            Some(VirtualCallTarget {
                owner: "sample/Backend",
                name: "remove",
                descriptor: "(Ljava/lang/String;I)Z",
            }),
            1,
            2,
        )
        .unwrap_err();

        assert_eq!(
            mismatch.target.as_ref().map(ToString::to_string),
            Some("sample/Backend.remove(Ljava/lang/String;I)Z".to_string())
        );
    }

    #[test]
    fn arity_failure_exposes_category_without_owner_or_callable_name() {
        let mut ir = IrFile::default();
        let unit = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: None,
        });
        let callee = ir.add_fun(IrFunction {
            name: "realCallableName".into(),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            body: Some(unit),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        let mismatched_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(callee)),
            dispatch_receiver: None,
            args: vec![],
        });
        ir.add_fun(IrFunction {
            name: "box".into(),
            params: vec![],
            ret: Ty::Unit,
            body: Some(mismatched_call),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        // The trace may identify `SensitiveFacade.realCallableName`, but the result read by the CLI
        // and survey is deliberately a stable category with neither source nor JVM owner spelling.
        let run = EmitRun::default();
        assert!(emit_for_test(&ir, "SensitiveFacade", &run).is_none());
        assert_eq!(run.inline_bail().as_deref(), Some("call arity mismatch"));
    }

    /// Emit one `box()` whose only statement is `call`, and report what the backend did with it.
    fn emit_single_call(ir: &mut IrFile, call: u32) -> (bool, Option<String>) {
        ir.add_fun(IrFunction {
            name: "box".into(),
            params: vec![],
            ret: Ty::Unit,
            body: Some(call),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        let run = EmitRun::default();
        let emitted = emit_for_test(ir, "Facade", &run).is_some();
        (emitted, run.inline_bail())
    }

    /// A CROSS-FILE top-level call whose argument vector is shorter than the parameters it was
    /// realized against. The operand contract refuses, so the file is skipped — the alternative is
    /// an `invokestatic` whose operand stack does not match its own descriptor.
    #[test]
    fn a_cross_file_call_short_of_its_parameters_is_refused_not_emitted() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::CrossFile {
                facade: krusty::types::type_name("other/OtherKt"),
                name: "takesTwo".into(),
                params: vec![Ty::Int, Ty::Int],
                ret: Ty::Unit,
                module_target: None,
                module_default_call: false,
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let (emitted, bail) = emit_single_call(&mut ir, call);
        assert!(!emitted, "a refused call must not produce a class file");
        assert_eq!(bail.as_deref(), Some("call arity mismatch"));
    }
    /// The same for a resolved classpath STATIC, which carries a verbatim JVM descriptor rather
    /// than semantic parameter types.
    #[test]
    fn a_classpath_static_call_short_of_its_descriptor_is_refused_not_emitted() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: krusty::types::type_name("kotlin/text/StringsKt"),
                name: "takesTwo".into(),
                descriptor: "(Ljava/lang/String;I)V".into(),
                inline: krusty::libraries::InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let (emitted, bail) = emit_single_call(&mut ir, call);
        assert!(!emitted, "a refused call must not produce a class file");
        assert_eq!(bail.as_deref(), Some("call arity mismatch"));
    }

    /// And for a VIRTUAL call, where the receiver is pushed before the arguments: a refusal must
    /// happen before anything reaches the operand stack.
    #[test]
    fn a_virtual_call_short_of_its_descriptor_is_refused_not_emitted() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::Const(IrConst::Null));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::realized_virtual(
                krusty::types::type_name("java/lang/String"),
                "takesTwo".into(),
                "(Ljava/lang/String;I)V".into(),
                None,
                false,
            )),
            dispatch_receiver: Some(receiver),
            args: vec![],
        });
        let (emitted, bail) = emit_single_call(&mut ir, call);
        assert!(!emitted, "a refused call must not produce a class file");
        assert_eq!(bail.as_deref(), Some("call arity mismatch"));
    }

    /// A construction against a verbatim descriptor, supplying `supplied` null operands.
    fn construction(ir: &mut IrFile, supplied: usize) -> u32 {
        let args = (0..supplied)
            .map(|_| ir.add_expr(IrExpr::Const(IrConst::Null)))
            .collect();
        ir.add_expr(IrExpr::New {
            internal: krusty::types::type_name("sample/Holder"),
            args,
            ctor_params: None,
            declared_params: None,
            ctor_desc: Some("(Ljava/lang/Object;Ljava/lang/Object;)V".into()),
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    /// A construction with an operand its constructor has no slot for is refused before `new`,
    /// rather than evaluating the extra operand and leaving it out of the invocation.
    #[test]
    fn a_construction_past_its_constructor_parameters_is_refused_not_emitted() {
        let mut ir = IrFile::default();
        let call = construction(&mut ir, 3);
        let (emitted, bail) = emit_single_call(&mut ir, call);
        assert!(
            !emitted,
            "a refused construction must not produce a class file"
        );
        assert_eq!(bail.as_deref(), Some("call arity mismatch"));
    }

    /// And one short of them: the descriptor, not the supplied count, fixes the slots to fill.
    #[test]
    fn a_construction_short_of_its_constructor_parameters_is_refused_not_emitted() {
        let mut ir = IrFile::default();
        let call = construction(&mut ir, 1);
        let (emitted, bail) = emit_single_call(&mut ir, call);
        assert!(
            !emitted,
            "a refused construction must not produce a class file"
        );
        assert_eq!(bail.as_deref(), Some("call arity mismatch"));
    }
}
