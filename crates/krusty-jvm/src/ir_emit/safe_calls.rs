//! JVM layout for safe-call guards and chains.

use super::{when, CodeBuilder, Emitter, IrConst, IrExpr, IrTypeOp, Label, Ty};
use krusty::fx_hash::{HashMap, HashSet};

/// Scope guard for a started safe-call chain whose tracking must be cleared once emitted.
pub(super) struct ActiveSafeCallChain {
    head: u32,
    added_members: Vec<u32>,
}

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
    /// The `null` of the innermost guard linked into each folded chain's shared null exit.
    null_results: HashMap<Label, u32>,
    /// The safe-call blocks nested inside a chain whose outermost block already marked the chain.
    members: HashSet<u32>,
    /// Safe-call receiver temporaries whose slot was reused from a stable local rather than
    /// entered into `FrameMap`.
    reused_receivers: HashSet<u32>,
    /// The temporary a safe-call guard's selector result is stored in, keyed by that guard:
    /// kotlinc declares it before the selector is evaluated, so the selector's own temporaries sit
    /// above it.
    selector_result_holds: HashMap<u32, (u32, Ty)>,
    /// The declarations of the temporaries of the later links of folded elvis chains, found on
    /// first use.
    elvis_chain_links: std::cell::OnceCell<HashSet<u32>>,
    /// Safe-call guards that share one null exit (`a?.b?.c`), by guard `When`: the label, and whether
    /// this guard is the chain's outermost one, which binds it and yields the null result.
    pub(super) safe_call_null_exits: HashMap<u32, (Label, bool)>,
    /// The chain selector whose line a folded safe-call comparison's declaration marks, by the
    /// comparison's `when`.
    pub(super) folded_answer_lines: HashMap<u32, u32>,
    /// The exact selector currently emitted by a safe-call guard. Its copied inline frame may
    /// need to adapt a value before the selector joins the null arm.
    pub(super) active_safe_call_selector: Option<ActiveSafeCallSelector>,
    /// The outermost blocks of chains whose start line was already written.
    started: HashSet<u32>,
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

    pub(super) fn record_null_result(&mut self, exit: Label, null_result: u32) {
        self.null_results.insert(exit, null_result);
    }

    pub(super) fn take_null_result(&mut self, exit: Label) -> Option<u32> {
        self.null_results.remove(&exit)
    }

    pub(super) fn hold_selector_result(&mut self, guard: u32, temporary: u32, ty: Ty) {
        self.selector_result_holds.insert(guard, (temporary, ty));
    }

    pub(super) fn take_selector_result_hold(&mut self, guard: u32) -> Option<(u32, Ty)> {
        self.selector_result_holds.remove(&guard)
    }

    pub(super) fn elvis_chain_links(&self, find: impl FnOnce() -> HashSet<u32>) -> &HashSet<u32> {
        self.elvis_chain_links.get_or_init(find)
    }

    /// Enter a safe-call chain headed by `head` with trailing `members`, returning `None` if a
    /// copy of that chain is already active.
    pub(super) fn enter_chain(
        &mut self,
        head: u32,
        members: impl IntoIterator<Item = u32>,
    ) -> Option<ActiveSafeCallChain> {
        if !self.started.insert(head) {
            return None;
        }
        let mut added_members = Vec::new();
        for member in members {
            if self.members.insert(member) {
                added_members.push(member);
            }
        }
        Some(ActiveSafeCallChain {
            head,
            added_members,
        })
    }

    /// Leave an active safe-call chain so a later emission of the same IR (for example, another
    /// copy of a `finally` block) marks its start line again.
    pub(super) fn leave_chain(&mut self, active: ActiveSafeCallChain) {
        self.started.remove(&active.head);
        for member in active.added_members {
            self.members.remove(&member);
        }
    }

    pub(super) fn is_member(&self, block: u32) -> bool {
        self.members.contains(&block)
    }

    pub(super) fn mark_reused_receiver(&mut self, index: u32) {
        self.reused_receivers.insert(index);
    }

    pub(super) fn is_reused_receiver(&self, index: u32) -> bool {
        self.reused_receivers.contains(&index)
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
        self.safe_call_chains.mark_reused_receiver(temporary);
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
            // A lambda's body is its own codegen in kotlinc (a spliced one is expanded where the
            // call places it), so a suspension in it never sits between the guard's load and the
            // selector's.
            let body = match self.ir.expr(expression) {
                IrExpr::Lambda { inline_body, .. } => *inline_body,
                _ => None,
            };
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                if Some(child) != body {
                    pending.push(child);
                }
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
            let shared = matches!(
                self.safe_call_chains.safe_call_null_exits.get(value),
                Some((_, false))
            );
            if self.ir.null_guards.contains(value) && !shared {
                self.emit(expression, code);
                return true;
            }
        }
        if let IrExpr::When { branches, .. } = node {
            if let [(Some(guard), null_result), (None, selector)] = branches.as_slice() {
                let shared = matches!(
                    self.safe_call_chains.safe_call_null_exits.get(&expression),
                    Some((_, false))
                );
                if self.ir.null_guards.contains(&expression) && !shared {
                    let end = code.new_label();
                    let entry_stack = code.stack_snapshot();
                    let elvis = self.ir.elvis_safe_call_guards.contains(&expression);
                    let (value_ty, selector_to_unit) = if elvis {
                        let ty = self.when_value_ty(expression);
                        (when::keeps_discarded_value(true, ty).then_some(ty), false)
                    } else {
                        let scalar = self.discarded_safe_call_scalar_wrapper(*selector);
                        let inlined = crate::line_numbers::realizes_inlined_call(
                            self.ir,
                            safe_call_selector_boundary(self.ir, *selector),
                        );
                        // kotlinc joins an inlined `Unit` selector's value with the null path and
                        // pops it after; `PopBackwardPropagation` drops the pair, except in a method
                        // too large for its analysis.
                        let selector_to_unit = inlined
                            && (scalar.is_some()
                                && self.lambda_body_scope.discards_unit_at(expression)
                                || scalar.is_none()
                                    && self.value_ty(*selector) == Ty::obj("kotlin/Unit"));
                        if selector_to_unit {
                            (Some(Ty::obj("kotlin/Unit")), true)
                        } else if scalar.is_none() && inlined && !self.diverges(*selector) {
                            // An inlined selector's reference value joins with the null path and is
                            // popped after, which kotlinc's pop propagation moves back onto the
                            // selector's last call, ahead of the inline frame's closing line.
                            let ty = self.when_value_ty(expression);
                            (when::keeps_discarded_value(true, ty).then_some(ty), false)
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

    /// Whether `value` is what a safe call an elvis folds selects. kotlinc folds the two into one
    /// expression typed by the elvis, so such a selector is read at the elvis's own type and is not
    /// kept boxed for the safe call's nullable join.
    pub(super) fn is_elvis_safe_call_selector(&self, value: u32) -> bool {
        self.ir.safe_calls.iter().any(|&block| {
            let IrExpr::Block {
                value: Some(guard), ..
            } = self.ir.expr(block)
            else {
                return false;
            };
            let IrExpr::When { branches, .. } = self.ir.expr(*guard) else {
                return false;
            };
            matches!(
                branches.as_slice(),
                [_, (None, selector)]
                    if safe_call_selector_boundary(self.ir, *selector) == value
            ) && crate::line_numbers::is_elvis_operand(self.ir, block)
        })
    }

    /// The call a discarded safe call's selector reads at its declared type, and the class its
    /// erased generic result is narrowed to before the discard: kotlinc writes `checkcast T; pop`.
    /// A scalar `T` is narrowed to its box, never unboxed.
    pub(super) fn erased_selector_narrowing(&self, arm: u32, selector: u32) -> Option<(u32, Ty)> {
        if arm != selector {
            return None;
        }
        let mut current = arm;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(current)
        {
            let target = super::ir_ty_to_jvm(&type_operand);
            let narrowed = if target.is_jvm_scalar() {
                target.boxed_ref()
            } else {
                Some(target).filter(|ty| ty.is_reference() && !super::jvm_is_erased_top(*ty))
            };
            if let Some(narrowed) = narrowed.filter(|narrowed| {
                (self.is_call_result_boundary(current, arg)
                    || (matches!(self.ir.expr(arg), IrExpr::MethodCall { .. })
                        && super::jvm_is_erased_top(self.value_ty(arg))))
                    && self.value_ty(arg).is_reference()
                    && !self.value_ty(arg).is_jvm_scalar()
                    && !krusty::jvm::names::same_type_descriptor(self.value_ty(arg), *narrowed)
            }) {
                return Some((arg, narrowed));
            }
            current = arg;
        }
        None
    }

    /// Keep a discarded nullable scalar through the safe call's join. The JVM optimizer
    /// distinguishes a box merged with null from a box discarded inside the selector.
    fn discarded_safe_call_scalar_wrapper(&self, selector: u32) -> Option<Ty> {
        // A value class the safe call's nullable result keeps boxed (`Result<T>?`, an `Int`-backed
        // class): the selector's `box-impl` joins with the null path, so kotlinc's optimizer keeps
        // it and the join discards the box.
        if let IrExpr::Call { callee, .. } = self.ir.expr(selector) {
            if let super::Callee::Static { owner, name, .. } = &**callee {
                if name == "box-impl" {
                    return Some(Ty::nullable(Ty::obj_name(*owner)));
                }
            }
        }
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
        // `JvmSafeCallChainFoldingLowering` does; a non-null value class or primitive there is
        // never `null`.
        let selector_boundary = safe_call_selector_boundary(self.ir, *selector);
        if self.ir.logical_type(selector_boundary).is_some_and(|ty| {
            !ty.is_nullable() && (self.is_value_class_ty(&ty) || is_primitive_scalar(&ty))
        }) {
            self.safe_call_chains.mark_never_null_guard(outer);
        }
        let label = match self.safe_call_chains.safe_call_null_exits.get(&outer) {
            Some(&(label, _)) => label,
            None => {
                let label = code.new_label();
                self.safe_call_chains
                    .safe_call_null_exits
                    .insert(outer, (label, true));
                label
            }
        };
        self.safe_call_chains
            .record_null_result(label, *null_result);
        self.safe_call_chains
            .safe_call_null_exits
            .insert(inner, (label, false));
        // This block's temporary is stored after the inner guard's jump.
        self.safe_call_chains
            .record_exit_temporary(label, temporary);
    }
}

/// A type the JVM holds as a primitive when it is not nullable.
fn is_primitive_scalar(ty: &Ty) -> bool {
    matches!(
        *ty,
        Ty::Int | Ty::Byte | Ty::Short | Ty::Long | Ty::Float | Ty::Double | Ty::Boolean | Ty::Char
    )
}

impl Emitter<'_> {
    /// kotlinc writes the line of a folded safe-call chain's innermost selector before the chain's
    /// own marks, and again at the chain's shared null exit (the `null` of that innermost guard).
    /// This marks the first on entry to the outermost block of a chain of two or more safe calls.
    /// A chain an elvis folds starts on its outermost selector's line instead.
    pub(super) fn mark_safe_call_chain_start(
        &mut self,
        block: u32,
        code: &mut CodeBuilder,
    ) -> Option<ActiveSafeCallChain> {
        if !self.ir.safe_calls.contains(&block) || self.safe_call_chains.is_member(block) {
            return None;
        }
        let elvis_operand = self.safe_call_chain_is_elvis_operand(block);
        let mut members = Vec::new();
        let mut current = block;
        let mut innermost = None;
        while let Some((null_result, next)) = self.safe_call_chain_link(current) {
            innermost = Some(null_result);
            let Some(next) = next else { break };
            members.push(next);
            current = next;
        }
        if members.is_empty() {
            return None;
        }
        let active = self.safe_call_chains.enter_chain(block, members)?;
        // An elvis folds the chain into its own marks: the chain starts on the line of its
        // outermost selector, and the innermost one marks after its receiver as in any chain.
        let start = if elvis_operand {
            Some(block)
        } else {
            innermost
        };
        if let Some(line) = start.and_then(|start| self.expression_start_line(start)) {
            code.mark_line(line);
        }
        Some(active)
    }

    /// Release an active safe-call chain started for the current expression emission.
    pub(super) fn finish_safe_call_chain(&mut self, active: Option<ActiveSafeCallChain>) {
        if let Some(active) = active {
            self.safe_call_chains.leave_chain(active);
        }
    }

    /// Whether `block` is the innermost link of a folded chain of safe calls, one a longer chain
    /// started at its outermost block.
    pub(super) fn is_innermost_safe_call_chain_member(&self, block: u32) -> bool {
        self.safe_call_chains.is_member(block)
            && self
                .safe_call_chain_link(block)
                .is_some_and(|(_, next)| next.is_none())
    }

    /// An elvis folded into the chain has its own line rows.
    fn safe_call_chain_is_elvis_operand(&self, block: u32) -> bool {
        crate::line_numbers::is_elvis_operand(self.ir, block)
    }

    /// The `null` of the innermost guard when `block` is the outermost block of a chain of two or
    /// more safe calls: the line kotlinc gives the chain's start.
    pub(super) fn safe_call_chain_start_anchor(&self, block: u32) -> Option<u32> {
        if !self.ir.safe_calls.contains(&block)
            || self.safe_call_chains.is_member(block)
            || self.safe_call_chain_is_elvis_operand(block)
        {
            return None;
        }
        let mut current = block;
        let mut innermost = None;
        let mut depth = 0;
        while let Some((null_result, next)) = self.safe_call_chain_link(current) {
            innermost = Some(null_result);
            depth += 1;
            let Some(next) = next else { break };
            current = next;
        }
        innermost.filter(|_| depth >= 2)
    }

    /// The `null` result of the guard of safe-call `block` and the safe-call block that
    /// initializes its receiver temporary, when there is one.
    fn safe_call_chain_link(&self, block: u32) -> Option<(u32, Option<u32>)> {
        let IrExpr::Block {
            stmts,
            value: Some(guard),
        } = self.ir.expr(block)
        else {
            return None;
        };
        if !self.ir.null_guards.contains(guard) {
            return None;
        }
        let IrExpr::When { branches, .. } = self.ir.expr(*guard) else {
            return None;
        };
        let [(Some(_), null_result), (None, _)] = branches.as_slice() else {
            return None;
        };
        let next = match stmts.as_slice() {
            [variable] => match self.ir.expr(*variable) {
                IrExpr::Variable {
                    init: Some(init), ..
                } if self.ir.safe_calls.contains(init) => Some(*init),
                _ => None,
            },
            _ => None,
        };
        Some((*null_result, next))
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
