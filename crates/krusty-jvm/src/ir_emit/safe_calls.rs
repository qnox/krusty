//! JVM layout for safe-call guards and chains.

use super::{when, CodeBuilder, Emitter, IrConst, IrExpr, IrTypeOp, Label, Ty};
use krusty::fx_hash::{HashMap, HashSet};

/// Folded safe-call chain state tracked across one method body.
#[derive(Default)]
pub(super) struct SafeCallChainState {
    /// A chain's receiver temporaries declared after its first guard already jumped to the
    /// shared null exit, by that exit: none of them is assigned on every path into it.
    exit_temporaries: HashMap<Label, Vec<u32>>,
    /// The outer guards of folded safe-call chains whose receiver temporary is a non-null value
    /// class: its null test is a constant `false` (kotlinc's `Equals` intrinsic), so no jump is
    /// written for it.
    never_null_guards: HashSet<u32>,
}

impl SafeCallChainState {
    pub(super) fn record_exit_temporary(&mut self, exit: Label, temporary: u32) {
        self.exit_temporaries
            .entry(exit)
            .or_default()
            .push(temporary);
    }

    pub(super) fn take_exit_temporaries(&mut self, exit: Label) -> Option<Vec<u32>> {
        self.exit_temporaries.remove(&exit)
    }

    pub(super) fn is_chained_receiver(&self, index: u32) -> bool {
        self.exit_temporaries
            .values()
            .any(|temporaries| temporaries.contains(&index))
    }

    pub(super) fn mark_never_null_guard(&mut self, guard: u32) {
        self.never_null_guards.insert(guard);
    }

    pub(super) fn take_never_null_guard(&mut self, guard: u32) -> bool {
        self.never_null_guards.remove(&guard)
    }
}

/// The selector being emitted and the local its guard proved non-null on that path.
pub(super) struct ActiveSafeCallSelector {
    pub(super) expression: u32,
    pub(super) non_null_local: Option<u32>,
}

impl Emitter<'_> {
    /// The JVM safe-call guard can reread a stable local directly. Reuse its slot for the
    /// guard's semantic temporary, which otherwise reserves a slot even if bytecode folding
    /// later removes every access to it.
    pub(super) fn reuse_stable_guard_receiver(
        &mut self,
        guard: u32,
        temporary: u32,
        initializer: Option<u32>,
        physical: Ty,
    ) -> bool {
        let Some(initializer) = initializer else {
            return false;
        };
        if self.ir.binding_read_stability.get(&initializer)
            != Some(&krusty::ir::IrBindingStability::Stable)
        {
            return false;
        }
        let IrExpr::GetValue(binding) = *self.ir.expr(initializer) else {
            return false;
        };
        let Some(&(slot, ty)) = self.slots.get(&binding) else {
            return false;
        };
        if self.unassigned_values.contains(&binding) || physical != ty || !ty.is_reference() {
            return false;
        }
        // Keep the receiver's separate local across a suspension bracket. Otherwise the null
        // check optimizer can turn the guard's load and the selector's load into a single stack
        // value that crosses beforeInlineCall.
        if self.guard_evaluates_suspend_call(guard) {
            return false;
        }
        self.slots.insert(temporary, (slot, ty));
        true
    }

    fn guard_evaluates_suspend_call(&self, guard: u32) -> bool {
        let mut pending = vec![guard];
        while let Some(expression) = pending.pop() {
            if self.machine_suspensions.contains_key(&expression)
                || self.calls_suspend_callee(expression)
            {
                return true;
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child);
            });
        }
        false
    }

    /// Emit a discarded safe call. A nullable scalar can survive to the branch join before
    /// being popped. A statement selector discards inside the guard.
    pub(super) fn emit_discarded_safe_call(
        &mut self,
        expression: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) -> bool {
        if let IrExpr::Block {
            value: Some(value), ..
        } = node
        {
            let shared = matches!(self.safe_call_null_exits.get(value), Some((_, false)));
            if self.ir.null_guards.contains(value) && !shared {
                self.emit(expression, code);
                return true;
            }
        }
        if let IrExpr::When { branches, .. } = node {
            if let [(Some(guard), null_result), (None, selector)] = branches.as_slice() {
                let shared = matches!(self.safe_call_null_exits.get(&expression), Some((_, false)));
                if self.ir.null_guards.contains(&expression) && !shared {
                    let end = code.new_label();
                    let entry_stack = code.stack_snapshot();
                    let elvis = self.ir.elvis_safe_call_guards.contains(&expression);
                    let (value_ty, selector_to_unit) = if elvis {
                        let ty = self.when_value_ty(expression);
                        (when::keeps_discarded_value(true, ty).then_some(ty), false)
                    } else {
                        let scalar = self.discarded_safe_call_scalar_wrapper(*selector);
                        let selector_to_unit = scalar.is_some()
                            && self.lambda_body_scope.discards_unit_at(expression)
                            && crate::line_numbers::realizes_inlined_call(
                                self.ir,
                                safe_call_selector_boundary(self.ir, *selector),
                            );
                        if selector_to_unit {
                            (Some(Ty::obj("kotlin/Unit")), true)
                        } else {
                            (scalar, false)
                        }
                    };
                    let result_ty = value_ty.unwrap_or(Ty::Unit);
                    self.emit_safe_call_guard(
                        expression,
                        (*guard, *null_result, *selector),
                        when::Emission::new(value_ty.is_none(), result_ty, entry_stack, end, None),
                        selector_to_unit,
                        code,
                    );
                    when::discard_joined_value(value_ty.is_some(), result_ty, code);
                    return true;
                }
            }
        }
        false
    }

    /// Keep a discarded nullable scalar through the safe call's join. The JVM optimizer
    /// distinguishes a box merged with null from a box discarded inside the selector.
    fn discarded_safe_call_scalar_wrapper(&self, selector: u32) -> Option<Ty> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(selector)
        else {
            return None;
        };
        let super::TyKind::Nullable(inner) = type_operand.kind() else {
            return None;
        };
        let physical = super::ir_ty_to_jvm(&inner);
        let source = self.value_ty(arg);
        if !physical.is_jvm_scalar()
            || source != source.non_null()
            || inner.is_unsigned()
            || source.is_unsigned()
            || super::ir_ty_to_jvm(&source) != physical
        {
            return None;
        }
        physical.boxed_ref()
    }

    pub(super) fn emit_safe_call_when(
        &mut self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
        emission: when::Emission,
        code: &mut CodeBuilder,
    ) -> bool {
        if !self.ir.null_guards.contains(&expression) {
            return false;
        }
        let [(Some(guard), null_result), (None, selector)] = branches else {
            return false;
        };
        self.emit_safe_call_guard(
            expression,
            (*guard, *null_result, *selector),
            emission,
            false,
            code,
        );
        true
    }

    /// A safe call whose receiver is itself a safe call yielding `null` — `a?.b?.c` — has one null
    /// exit, as kotlinc's safe-call chain folding gives it: the inner guard jumps straight to the
    /// outer guard's null path, which the outer guard binds. `block` is a safe call's block; this
    /// links its guard with the guard initializing its receiver temporary.
    pub(super) fn link_safe_call_chain(&mut self, block: u32, code: &mut CodeBuilder) {
        if self.ir.safe_calls.contains(&block) {
            if let IrExpr::Block {
                stmts,
                value: Some(guard),
            } = self.ir.expr(block)
            {
                self.guard_receiver_declaration =
                    stmts.first().map(|&declaration| (declaration, *guard));
            }
        }
        let guard_of = |emitter: &Self, block: u32| match emitter.ir.expr(block) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if emitter.ir.null_guards.contains(value) => Some((stmts.clone(), *value)),
            _ => None,
        };
        let Some((stmts, outer)) = guard_of(self, block) else {
            return;
        };
        let [variable] = stmts.as_slice() else {
            return;
        };
        let IrExpr::Variable {
            index: temporary,
            init: Some(init),
            ..
        } = *self.ir.expr(*variable)
        else {
            return;
        };
        let Some((_, inner)) = guard_of(self, init) else {
            return;
        };
        // kotlinc folds a chain of safe calls only; a value-class conversion guarding one keeps
        // the safe call's own null exit.
        if [outer, inner]
            .iter()
            .any(|guard| self.ir.jvm_value_class_null_guards.contains(guard))
        {
            return;
        }
        // Both guards must take the guard layout, or the shared exit would never be bound.
        let guard_shaped = |emitter: &Self, guard: u32| match emitter.ir.expr(guard) {
            IrExpr::When { branches, .. } => {
                matches!(branches.as_slice(), [(Some(_), _), (None, _)]).then(|| branches.clone())
            }
            _ => None,
        };
        if guard_shaped(self, outer).is_none() {
            return;
        }
        let Some(branches) = guard_shaped(self, inner) else {
            return;
        };
        let [(Some(_), null_result), (None, selector)] = branches.as_slice() else {
            return;
        };
        if !matches!(self.ir.expr(*null_result), IrExpr::Const(IrConst::Null))
            || self.diverges(*selector)
        {
            return;
        }
        // The folded chain types the receiver temporary by the inner selector, as kotlinc's
        // `JvmSafeCallChainFoldingLowering` does; a non-null value class there is never `null`.
        let selector_boundary = safe_call_selector_boundary(self.ir, *selector);
        if self
            .ir
            .logical_type(selector_boundary)
            .is_some_and(|ty| !ty.is_nullable() && self.is_value_class_ty(&ty))
        {
            self.safe_call_chains.mark_never_null_guard(outer);
        }
        let label = match self.safe_call_null_exits.get(&outer) {
            Some(&(label, _)) => label,
            None => {
                let label = code.new_label();
                self.safe_call_null_exits.insert(outer, (label, true));
                label
            }
        };
        self.safe_call_null_exits.insert(inner, (label, false));
        // This block's temporary is stored after the inner guard's jump.
        self.safe_call_chains
            .record_exit_temporary(label, temporary);
    }
}

/// The value boundary inside the exact coercion shape that common lowering puts around every
/// safe-call selector. This strips only that contract: a nullable result has an implicit
/// coercion, while a `Unit` result is `{ selector; Unit }`.
pub(super) fn safe_call_selector_boundary(ir: &krusty::ir::IrFile, expression: u32) -> u32 {
    match ir.expr(expression) {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => *arg,
        IrExpr::Block {
            stmts,
            value: Some(value),
        } if matches!(ir.expr(*value), IrExpr::UnitInstance) => {
            let [effect] = stmts.as_slice() else {
                return expression;
            };
            *effect
        }
        _ => expression,
    }
}
