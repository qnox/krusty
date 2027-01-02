//! `when` expressions (and every `if` the frontend lowers to one): their recorded result types,
//! JVM integer switches, and the chain of conditional branches.

use super::*;

mod erased_branch_tail;
mod integer_bucket_order;
#[cfg(test)]
mod result_tests;
#[cfg(test)]
mod safe_call_line_tests;
mod switch;

/// Whether a discarded `when` still joins a value, as kotlinc's `visitWhen` has it: only a `when`
/// that is not exhaustive, or whose type is `Unit`, discards each branch's value in the branch
/// (outside a switch: see [`Emitter::is_unit_switch`]).
/// Any other materializes every branch at its type, and the statement discarding the `when` pops
/// the joined value once; `PopBackwardPropagation` then drops that `pop` where the branches'
/// pushes are cheap enough to drop with it. Whether a `when` or `if` ending in an `else if` chain
/// is exhaustive is recorded by common lowering, as fir2ir decides its type.
pub(super) fn keeps_discarded_value(exhaustive: bool, result_ty: Ty) -> bool {
    exhaustive && !matches!(result_ty, Ty::Unit | Ty::Nothing)
}

/// The `pop` of a discarded `when`'s joined value, when it keeps one and a branch reaches the join.
pub(super) fn discard_joined_value(keeps_value: bool, result_ty: Ty, code: &mut CodeBuilder) {
    if keeps_value && !code.is_dead() {
        discard(result_ty, code);
    }
}

/// Every live arrival at a value `when`'s end carries the entry operands and the joined value. The
/// linear counter shows that only when the last arm falls through: after a throwing last arm (the
/// implicit `NoWhenBranchMatchedException`, an `else throw`, a safe call's throwing null path) it
/// is back at the entry height, and a consumer that discards by the counter would leave the joined
/// value behind.
fn land_joined_value(
    is_stmt: bool,
    entry_stack: &StackSnapshot,
    result_ty: Ty,
    code: &mut CodeBuilder,
) {
    if !is_stmt && !code.is_dead() {
        code.restore_stack_with_result(entry_stack, slot_words(result_ty) as u8);
    }
}

/// The merge contract shared by every emitted case body.
pub(super) struct Emission {
    is_stmt: bool,
    result_ty: Ty,
    entry_stack: StackSnapshot,
    end: Label,
    terminal_target: Option<Label>,
    /// Whether the join's value is only popped, never read.
    discarded_join: bool,
    /// The consumer's reference conversion each value branch applies itself.
    branch_cast: Option<Ty>,
    /// Whether a smart-cast branch value is left uncast for that conversion. A safe cast's
    /// success branch writes the cast the safe cast itself is.
    uncast_smart_casts: bool,
}

impl Emission {
    pub(super) fn new(
        is_stmt: bool,
        result_ty: Ty,
        entry_stack: StackSnapshot,
        end: Label,
        terminal_target: Option<Label>,
    ) -> Self {
        Self {
            is_stmt,
            result_ty,
            entry_stack,
            end,
            terminal_target,
            discarded_join: false,
            branch_cast: None,
            uncast_smart_casts: false,
        }
    }

    pub(super) fn casting_branches(mut self, target: Option<Ty>) -> Self {
        self.branch_cast = target;
        self
    }

    pub(super) fn uncasting_smart_casts(mut self, uncast: bool) -> Self {
        self.uncast_smart_casts = uncast;
        self
    }

    pub(super) fn discarding_join(mut self, discarded: bool) -> Self {
        self.discarded_join = discarded;
        self
    }
}

impl Emitter<'_> {
    /// The failure an exhaustive `when` without an `else` reaches when no branch matches.
    pub(super) fn emit_no_when_branch_matched(&mut self, code: &mut CodeBuilder) {
        let exception = self.cw.class_ref("kotlin/NoWhenBranchMatchedException");
        code.new_obj(exception);
        code.dup();
        let constructor = self
            .cw
            .methodref("kotlin/NoWhenBranchMatchedException", "<init>", "()V");
        code.invokespecial(constructor, 0, 0);
        code.athrow();
    }

    /// The conditional whose branches apply a reference conversion of `expression` to `target`,
    /// where kotlinc places it, instead of once after the join: `expression` itself, or the value
    /// of the blocks that scope its temporaries (an elvis's checked receiver).
    pub(super) fn conditional_distributing_to(&self, expression: u32, target: Ty) -> Option<u32> {
        self.distribution_candidate(expression, target, false, false)
    }

    /// [`Self::conditional_distributing_to`]; `of_elvis_arm` says `expression` is an arm of an
    /// elvis that distributes, whose own arms then convert even where one never returns.
    fn conditional_distributing(
        &self,
        expression: u32,
        target: Ty,
        of_elvis_arm: bool,
    ) -> Option<u32> {
        self.distribution_candidate(expression, target, false, of_elvis_arm)
    }

    /// [`Self::conditional_distributing_to`] for a conversion the flow proved at the conditional
    /// itself (`val n: Number = if (c) 1 else 2L`), which kotlinc completes at the declared type:
    /// a scalar join boxes in each branch, into the wrapper (`Int?`) or a supertype of it
    /// (`Number`, `Comparable<Int>`), never into `Any`, which leaves the one box after the join.
    /// A conversion that only consumes the conditional's joined value (a call argument) boxes it
    /// once after the join.
    pub(super) fn flow_cast_distributing_to(&self, expression: u32, target: Ty) -> Option<u32> {
        self.distribution_candidate(expression, target, true, false)
    }

    fn distribution_candidate(
        &self,
        expression: u32,
        target: Ty,
        scalar_joins: bool,
        of_elvis_arm: bool,
    ) -> Option<u32> {
        let mut conditional = expression;
        while let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(conditional)
        {
            if self.ir.is_inline_copy(conditional)
                || self.ir.is_inline_result_boundary(conditional)
                || self.ir.external_inline_expansions.contains(&conditional)
                || self.ir.external_frame_closes.contains_key(&conditional)
            {
                return None;
            }
            conditional = *value;
        }
        // An elvis whose fallback never returns (`v ?: throw …`) has the left operand's type, so
        // its consumer converts the value once after the join.
        // Similarly, an elvis typed narrower than its consumer (e.g. a call argument whose arms
        // join at a common supertype narrower than the parameter) converts once after the join.
        if !of_elvis_arm
            && (self.ir.whens.elvises.contains_key(&conditional)
                || self.ir.elvis_safe_call_guards.contains(&conditional))
            && !krusty::jvm::names::same_type_descriptor(self.when_value_ty(conditional), target)
        {
            return None;
        }
        if let (
            false,
            IrExpr::When {
                branches,
                origin: krusty::ir::IrWhenOrigin::Synthesized,
            },
        ) = (of_elvis_arm, self.ir.expr(conditional))
        {
            if branches.iter().any(|(_, body)| self.diverges(*body)) {
                return None;
            }
        }
        (matches!(self.ir.expr(conditional), IrExpr::When { .. })
            && !self.erased_results.contains(&conditional)
            && target.is_reference()
            && (self.when_value_ty(conditional).is_reference()
                || (scalar_joins
                    && self.when_value_ty(conditional).is_jvm_scalar()
                    && !crate::ir_emit::declaration_types::jvm_is_erased_top(target))))
        .then_some(conditional)
    }

    /// The type a branch's value has when its conversion to the join's consumer is written: a
    /// scalar branch was boxed into its wrapper, and any other keeps the join's type.
    pub(super) fn distributed_branch_source(&self, body: u32, joined: Ty) -> Ty {
        let value = self.value_ty(body);
        if value.is_jvm_scalar() {
            value.boxed_ref().unwrap_or(joined)
        } else {
            joined
        }
    }

    /// Emit `expression` for a consumer that converts it to `expected`. A conditional's branches
    /// apply a reference conversion where they produce the value; answers whether they did, so
    /// the consumer writes none.
    pub(super) fn emit_value_distributing(
        &mut self,
        expression: u32,
        expected: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        self.emit_value_distributing_from(expression, expected, false, code)
    }

    fn emit_value_distributing_from(
        &mut self,
        expression: u32,
        expected: Ty,
        of_elvis_arm: bool,
        code: &mut CodeBuilder,
    ) -> bool {
        let target = ir_ty_to_jvm(&expected);
        let Some(conditional) = self.conditional_distributing(expression, target, of_elvis_arm)
        else {
            self.emit_value(expression, code);
            return false;
        };
        self.branch_casts.insert(conditional, target);
        self.emit_value(expression, code);
        self.branch_casts.remove(&conditional).is_none()
    }

    /// The JVM value a `when` leaves at its end: the JVM type a backend pass realized it with,
    /// else the erasure of the result the checker typed it at or that the pass which built it
    /// recorded. Emission never joins its branches' values; a value `when` without a recorded
    /// result is rejected.
    pub(super) fn when_value_ty(&self, expression: u32) -> Ty {
        if let Some(realized) = self.ir.physical_type(expression) {
            return realized;
        }
        if let Some(result) = self.ir.when_result_type(expression) {
            return ir_ty_to_jvm(&result);
        }
        let IrExpr::When { branches, .. } = self.ir.expr(expression) else {
            unreachable!("only a `when` has a when result");
        };
        if branches.iter().any(|(condition, _)| condition.is_none()) {
            self.run
                .set_emit_error("a value `when` has no recorded result type".to_string());
            // The class is refused already; a reference only keeps the rest of this method's
            // emission well-formed until the refusal discards it.
            return Ty::obj_name(krusty::types::wk::java_object());
        }
        Ty::Unit
    }

    /// The JVM value a `when` leaves on the stack in value position: `kotlin/Unit` for an
    /// exhaustive `Unit` switch (whose arms materialize `Unit.INSTANCE` themselves), else the
    /// `when`'s recorded result type.
    pub(super) fn when_emitted_value_ty(&self, expression: u32) -> Ty {
        if self.is_unit_switch(expression) {
            Ty::obj("kotlin/Unit")
        } else {
            self.when_value_ty(expression)
        }
    }

    fn emit_discarded_safe_call_null_anchor(
        &mut self,
        line_owner: u32,
        after_diverging: bool,
        code: &mut CodeBuilder,
    ) {
        let before = code.bytes.len();
        if after_diverging {
            // The dead lines stand in front of this jump target in kotlinc's list, so the
            // target's own mark leaves them in place.
            code.keep_dead_lines();
        }
        self.write_start_site(line_owner, crate::line_numbers::visit_discarded_const, code);
        if code.bytes.len() == before {
            code.nop();
        }
    }

    /// A safe call's guard laid out as kotlinc writes it: `ifnull` to the null path, the selector
    /// falling through — `aload t; ifnull N; <selector>; goto E; N: <null result>; E:`. A guard
    /// inside a chain (see `link_safe_call_chain`) jumps to the chain's null exit and leaves
    /// its selector's value for the next guard.
    pub(super) fn emit_safe_call_guard(
        &mut self,
        expression: u32,
        (guard, null_result, selector): (u32, u32, u32),
        emission: Emission,
        selector_to_unit: bool,
        code: &mut CodeBuilder,
    ) {
        let exit = self.safe_call_null_exits.remove(&expression);
        let null_path = exit.map_or_else(|| code.new_label(), |(label, _)| label);
        // A guard folded to a constant `null` receiver jumps unconditionally: the selector is dead
        // and is not laid down, as `emit_when` treats a constant-false arm.
        let always_null = if self.safe_call_chains.take_never_null_guard(expression) {
            // `x == null` on a non-null value class: the operand is evaluated and dropped.
            self.emit_discarded_comparison(guard, code);
            false
        } else {
            self.emit_cond_branch(guard, null_path, true, code)
        };
        let emit_arm = |emitter: &mut Self,
                        arm: u32,
                        after_diverging: bool,
                        code: &mut CodeBuilder| {
            let materializes_unit = selector_to_unit && arm == selector;
            if emission.is_stmt || materializes_unit {
                // A discarded value is never materialized: its implicit conversion (boxing into the
                // safe call's nullable result) is not written, and a discarded constant is nothing
                // at all, not a push and a `pop`.
                let mut arm = arm;
                // The safe call's result is the selector read at its declared type, so kotlinc
                // narrows an erased generic result before the discard: `checkcast T; pop`.
                if let Some((call, narrowed)) = emitter.erased_selector_narrowing(arm, selector) {
                    emitter.emit_value(call, code);
                    let diverges = emitter.diverges(call);
                    if !diverges {
                        let class = emitter
                            .cw
                            .class_ref(&krusty::jvm::names::instanceof_internal_name(narrowed));
                        code.checkcast(class);
                        code.pop();
                    }
                    return diverges;
                }
                while let IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = emitter.ir.expr(arm)
                {
                    arm = *arg;
                }
                match emitter.ir.expr(arm) {
                    // kotlinc lowers discarded `Unit` safe calls with a `null` null-arm at
                    // the safe call's position, marks that constant's line (except after a
                    // diverging selector, whose null path keeps no mark), and leaves a `nop`
                    // after simplifying `aconst_null; pop`. Emitting `nop` on the null path
                    // also separates `null_path` from the following statement so `temporaries`
                    // places the folded `pop` before the next statement's line, and
                    // `redundant_nops` drops unneeded `nop`s afterwards.
                    IrExpr::Const(_) => {
                        emitter.emit_discarded_safe_call_null_anchor(arm, after_diverging, code);
                    }
                    IrExpr::UnitInstance if arm == null_result => {
                        let line_owner = if emitter.ir.start_line(arm).is_some()
                            || emitter.ir.source_line(arm).is_some()
                        {
                            arm
                        } else {
                            guard
                        };
                        emitter.emit_discarded_safe_call_null_anchor(
                            line_owner,
                            after_diverging,
                            code,
                        );
                    }
                    IrExpr::UnitInstance => {}
                    _ => emitter.emit(arm, code),
                }
                let diverges = emitter.discarding_diverges(arm);
                if materializes_unit && !diverges {
                    let unit = emitter
                        .cw
                        .fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                    code.getstatic(unit, 1);
                }
                diverges
            } else if emission.branch_cast.is_some()
                && emitter.ir.elvis_safe_call_guards.contains(&expression)
            {
                // An elvis's folded safe call converts each branch to the consumer's type where
                // it produces the value, as the elvis's own branches do.
                emitter.emit_when_arm(
                    arm,
                    false,
                    false,
                    (
                        emission.result_ty,
                        emission.branch_cast,
                        emission.uncast_smart_casts,
                    ),
                    true,
                    code,
                )
            } else {
                emitter.emit_value(arm, code);
                emitter.adapt_physical_operand_for(
                    arm,
                    emitter.value_ty(arm),
                    emission.result_ty,
                    code,
                );
                emitter.diverges(arm)
            }
        };
        let selector_boundary = super::safe_calls::safe_call_selector_boundary(self.ir, selector);
        let non_null_local = match self.ir.expr(expression) {
            IrExpr::When {
                origin: krusty::ir::IrWhenOrigin::SafeCallGuard { guarded_local, .. },
                ..
            } => Some(*guarded_local),
            _ => None,
        };
        let enclosing_safe_call_selector =
            self.active_safe_call_selector
                .replace(super::safe_calls::ActiveSafeCallSelector {
                    expression: selector_boundary,
                    non_null_local,
                });
        // kotlinc declares the temporary the selector's result is stored in before evaluating it,
        // so the selector's own temporaries sit above it. Its declaration enters it for good.
        let result_hold = self
            .safe_call_chains
            .take_selector_result_hold(expression)
            .filter(|(index, _)| !self.slots.contains_key(index));
        if let Some((index, ty)) = result_hold {
            self.frame
                .enter(super::frame_map::FrameKey::Value(index), ty);
        }
        let selector_diverges = always_null || emit_arm(self, selector, false, code);
        if let Some((index, _)) = result_hold {
            self.frame.leave(super::frame_map::FrameKey::Value(index));
        }
        self.active_safe_call_selector = enclosing_safe_call_selector;
        if !selector_diverges
            && (self.inside_condition || matches!(exit, Some((_, false))))
            && crate::line_numbers::realizes_inlined_call(self.ir, selector_boundary)
        {
            // In a condition or safe-call chain, execution after an inlined selector resumes
            // on the caller's line at the jump or outer null check, after the inline frame's
            // provisional resumption nop.
            let line = code.line_marks().last().map(|&(_, line)| line);
            if let Some(line) = line {
                code.resume_inlined_line_after_trailing_nop(line);
            }
        }
        if matches!(exit, Some((_, false))) {
            return;
        }
        if selector_diverges {
            code.record_dead_goto(emission.end, null_path);
        } else {
            code.goto(emission.end);
        }
        self.bind(null_path, code);
        // A chain's inner guards jumped here before its later receiver temporaries were stored.
        if let Some(temporaries) = self.safe_call_chains.take_exit_temporaries(null_path) {
            self.unassigned_values.extend(temporaries);
        }
        code.restore_stack(&emission.entry_stack);
        let next_link = self.is_elvis_chain_link(null_result);
        let chain_end =
            Some(self.folded_chain_line(expression)).filter(|&line| line != 0 && !next_link);
        if let Some(line) = chain_end {
            // The chain's last link, folded into its safe call's guard, marks the line the chain
            // starts on at the fold's condition, as an elvis of its own would.
            self.mark_expression_line(expression, line, code);
            code.nop();
        } else if self.ir.elvis_safe_call_guards.contains(&expression) && !next_link {
            // kotlinc emits the folded Elvis condition before the fallback's line. Keep that
            // boundary so folding the null test puts its pop before the fallback line mark. A
            // link whose fallback is the chain's next link has no such condition: the pop stands
            // after the link's own line row.
            code.nop();
        }
        // A folded chain's shared null exit is the innermost guard's `null`.
        let chain_null = self.safe_call_chains.take_null_result(null_path);
        // Only a plain `null` outcome is replaced; an elvis fused into the guard keeps its fallback.
        let null_arm = chain_null
            .filter(|_| {
                !emission.is_stmt
                    && matches!(self.ir.expr(null_result), IrExpr::Const(IrConst::Null))
            })
            .unwrap_or(null_result);
        let _ = emit_arm(self, null_arm, selector_diverges, code);
        self.bind(emission.end, code);
        land_joined_value(
            emission.is_stmt,
            &emission.entry_stack,
            emission.result_ty,
            code,
        );
    }
}

impl Emitter<'_> {
    pub(super) fn emit_when(
        &mut self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
        discarded: bool,
        code: &mut CodeBuilder,
    ) {
        self.emit_when_as(expression, branches, discarded, false, code);
    }

    /// Whether `expression` is an exhaustive `Unit` `when` that dispatches through a switch.
    /// kotlinc's `SwitchGenerator` materializes every arm of one, `Unit` included, so in statement
    /// position the joined `Unit` is popped (`PopBackwardPropagation` drops both where the method
    /// is small enough for it).
    pub(super) fn is_unit_switch(&self, expression: u32) -> bool {
        let IrExpr::When { branches, .. } = self.ir.expr(expression) else {
            return false;
        };
        let has_else = branches.iter().any(|(c, _)| c.is_none());
        let exhaustive_result = self.ir.whens.exhaustive.get(&expression).copied();
        let result_ty = self.when_value_ty(expression);
        (has_else || exhaustive_result.is_some())
            && result_ty == Ty::Unit
            && !self.machine_suspensions.contains_key(&expression)
            && self.switch_plan(expression, branches).is_some()
    }

    /// If `block` is a common-lowering `Unit` wrapper around an exhaustive `Unit` switch, return
    /// the inner expression so emission materializes `Unit.INSTANCE` in each switch arm instead
    /// of emitting a trailing singleton after the join.
    pub(super) fn unit_switch_wrapper_effect(&self, block: u32) -> Option<u32> {
        if !self.ir.whens.unit_value_wrappers.contains(&block) {
            return None;
        }
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return None;
        };
        let [effect] = stmts.as_slice() else {
            return None;
        };
        let when = match self.ir.expr(*effect) {
            IrExpr::When { .. } => *effect,
            IrExpr::Block {
                value: Some(when), ..
            } => *when,
            _ => return None,
        };
        self.is_unit_switch(when).then_some(*effect)
    }

    /// A statement [`Self::is_unit_switch`] `when` that leaves its joined `Unit` on the stack: the
    /// last statement of a block, whose `Unit` value kotlinc discards after the block's locals
    /// end.
    pub(super) fn emit_unit_switch_value(&mut self, expression: u32, code: &mut CodeBuilder) {
        let IrExpr::When { branches, .. } = self.ir.expr(expression).clone() else {
            unreachable!("a unit switch is a `when`");
        };
        self.emit_when_as(expression, &branches, true, true, code);
    }

    fn emit_when_as(
        &mut self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
        discarded: bool,
        keeps_unit: bool,
        code: &mut CodeBuilder,
    ) {
        let end = code.new_label();
        // Each branch starts at the pre-condition height, not the linear counter left by the prior
        // body. Resetting at `next` prevents a phantom operand in later branch bodies.
        let entry_stack = code.stack_snapshot();
        let has_else = branches.iter().any(|(c, _)| c.is_none());
        let exhaustive_result = self.ir.whens.exhaustive.get(&expression).copied();
        if branches.is_empty() && exhaustive_result.is_none() {
            return;
        }
        // A no-`else` or `Unit` `when` is a statement, so nothing reaches the stack at `end`.
        let mut result_ty = self.when_value_ty(expression);
        if result_ty.is_jvm_scalar() && !discarded {
            if let Some(&target) = self.branch_casts.get(&expression) {
                // The branches box into the consumer's reference type, so the join holds it.
                result_ty = target;
            }
        }
        let is_stmt =
            (!has_else && exhaustive_result.is_none()) || result_ty == Ty::Unit || discarded;
        let enclosing_terminal_target = self.terminal_statement_target.take();
        // Only an elvis's folded safe call distributes the consumer's conversion; any other safe
        // call leaves it to its consumer.
        // The checker types the elvis at the consumer's type when that type reaches it; an elvis
        // typed narrower is converted once, after its join, as kotlinc does.
        let guard_cast = if is_stmt
            || !self.ir.elvis_safe_call_guards.contains(&expression)
            || !self.branch_casts.get(&expression).is_some_and(|target| {
                krusty::jvm::names::same_type_descriptor(ir_ty_to_jvm(&result_ty), *target)
            }) {
            None
        } else {
            self.branch_casts.remove(&expression)
        };
        if self.emit_safe_call_when(
            expression,
            branches,
            Emission::new(is_stmt, result_ty, entry_stack.clone(), end, None)
                .casting_branches(guard_cast),
            code,
        ) {
            return;
        }
        if let Some(target) = guard_cast {
            self.branch_casts.insert(expression, target);
        }
        let exhaustive = has_else || exhaustive_result.is_some();
        // A signature-polymorphic call ending a branch of a statement is invoked as returning
        // `void`: kotlinc coerces its value to `Unit`, so no branch joins a value.
        let keeps_value = discarded
            && keeps_discarded_value(exhaustive, result_ty)
            && !branches
                .iter()
                .any(|(_, body)| self.ends_in_polymorphic_call(*body));
        let is_stmt = is_stmt && !keeps_value;
        let terminal_target = is_stmt.then_some(enclosing_terminal_target).flatten();
        // A `when` comparing ONE Int, Char or String local against constants is a JVM switch in kotlinc, not a chain
        // of comparisons. Everything above (the result type, the statement/value decision, the entry
        // height) applies unchanged; only the dispatch differs.
        if let Some(mut plan) = self.switch_plan(expression, branches) {
            // A nullable Unit join uses the same class descriptor as boxed Unit. Its arms still
            // supply their own values, including null.
            let coerces_to_unit = result_ty == Ty::Unit
                || self.ir.when_result_type(expression) == Some(krusty::types::Ty::Unit);
            let (is_stmt, result_ty, keeps_value, terminal_target) = if exhaustive
                && result_ty == Ty::Unit
                && !self.machine_suspensions.contains_key(&expression)
            {
                (
                    false,
                    Ty::obj("kotlin/Unit"),
                    discarded && !keeps_unit,
                    None,
                )
            } else {
                (is_stmt, result_ty, keeps_value, terminal_target)
            };
            // The line goes through the inline mapping like every other mark of this expression.
            plan.switch_line = self
                .if_type_switch_line(expression)
                .map(|line| self.mapped_expression_line(expression, line));
            if !has_else && exhaustive_result.is_some() {
                plan.no_branch_matched = Some(self.ir.whens.source_lines.get(&expression).copied());
            }
            let switch_cast = if is_stmt {
                None
            } else {
                self.branch_casts.remove(&expression)
            };
            self.emit_switch(
                &plan,
                coerces_to_unit,
                Emission::new(
                    is_stmt,
                    result_ty,
                    entry_stack.clone(),
                    end,
                    terminal_target,
                )
                .discarding_join(keeps_value)
                .casting_branches(switch_cast),
                code,
            );
            if terminal_target.is_none() {
                land_joined_value(is_stmt, &entry_stack, result_ty, code);
            }
            self.drop_joined_value(branches, keeps_value, result_ty, code);
            return;
        }
        // kotlinc's `visitWhen` marks a source `when`'s own line and writes a `nop` on it before
        // the first branch, so a debugger stops on the `when` line. The nop survives only where a
        // debug point needs it, as every nop does.
        // Every other `when`, an `if` included, still marks its own line there: a condition on a
        // later line marks that one at the same offset, and both entries stay.
        if let Some(&line) = self.ir.whens.source_lines.get(&expression) {
            let lines = crate::line_numbers::NodeLines {
                source_line: Some(line),
            };
            self.write_site(
                expression,
                crate::line_numbers::visit_when(true, lines),
                code,
            );
        } else {
            self.mark_line_before_operands(expression, code);
        }
        // kotlinc converts to the consumer's type where each branch produces its value, so the
        // conditional's join already holds it. Only this chain of branches distributes the
        // conversion; every other shape leaves it to the consumer.
        let branch_cast = if is_stmt {
            None
        } else {
            self.branch_casts.remove(&expression)
        };
        let uncast_smart_casts = !self.ir.whens.safe_casts.contains_key(&expression);
        if let [(Some(null_test), rhs), (None, lhs)] = branches {
            if let Some(&line) = self.ir.whens.elvises.get(&expression) {
                self.emit_folded_elvis(
                    expression,
                    line,
                    (*null_test, *rhs, *lhs),
                    Emission::new(is_stmt, result_ty, entry_stack.clone(), end, None)
                        .casting_branches(branch_cast)
                        .uncasting_smart_casts(uncast_smart_casts),
                    code,
                );
                discard_joined_value(keeps_value, result_ty, code);
                return;
            }
        }
        for (index, (cond, body)) in branches.iter().enumerate() {
            match cond {
                Some(c) => {
                    // Skip to the next branch when this condition is false (fused comparison branch).
                    let next = code.new_label();
                    // A constant-false condition emits `goto next`; do not lay down its unreachable,
                    // unframed body. Suspend flattening produces this shape for some do-while loops.
                    if self.emit_when_condition(*c, next, false, code) {
                        self.bind(next, code);
                        code.restore_stack(&entry_stack);
                        continue;
                    }
                    let diverges = self.emit_when_arm(
                        *body,
                        is_stmt,
                        keeps_value,
                        (result_ty, branch_cast, uncast_smart_casts),
                        false,
                        code,
                    );
                    if !diverges || index + 1 < branches.len() {
                        // Fall through only across empty ELSE branches. An empty conditional branch
                        // still evaluates its condition, which the selected arm must skip.
                        let nothing_follows = branches[index + 1..]
                            .iter()
                            .all(|(condition, rest)| {
                                condition.is_none()
                                    && matches!(self.ir.expr(*rest), IrExpr::Block { stmts, value } if stmts.is_empty() && value.is_none())
                            })
                            && (has_else || exhaustive_result.is_none());
                        let falls_into_end = is_stmt && nothing_follows;
                        // kotlinc's `visitWhen` leaves every conditional branch with a `goto`,
                        // after a diverging one too.
                        if !falls_into_end && diverges {
                            code.record_dead_goto(end, next);
                        } else if !falls_into_end {
                            code.goto(end);
                        }
                    }
                    self.bind(next, code);
                    // `next` is reached only via the conditional jump above, where the stack is back at the
                    // pre-branch baseline — reset the linear counter (the just-emitted branch body left its
                    // value on the counter, but not on this control path).
                    code.restore_stack(&entry_stack);
                }
                None => {
                    // The else is last — it falls through to `end` (no goto needed).
                    let _ = self.emit_when_arm(
                        *body,
                        is_stmt,
                        keeps_value,
                        (result_ty, branch_cast, uncast_smart_casts),
                        false,
                        code,
                    );
                }
            }
        }
        if !has_else && exhaustive_result.is_some() {
            // fir2ir builds the implicit `else -> throw NoWhenBranchMatchedException()` at the
            // `when`'s own offsets, and kotlinc's `visitThrow` marks that line.
            if let Some(&line) = self.ir.whens.source_lines.get(&expression) {
                code.mark_line(line);
            }
            self.emit_no_when_branch_matched(code);
        }
        self.bind(end, code);
        land_joined_value(is_stmt, &entry_stack, result_ty, code);
        self.drop_joined_value(branches, keeps_value, result_ty, code);
    }

    /// Pop a discarded `when`'s joined value. It is the last branch's value that reaches the join,
    /// whose line is the one kotlinc gives a later block-result check.
    fn drop_joined_value(
        &mut self,
        branches: &[(Option<u32>, u32)],
        keeps_value: bool,
        result_ty: Ty,
        code: &mut CodeBuilder,
    ) {
        if keeps_value && !code.is_dead() {
            let last = branches
                .iter()
                .rev()
                .find(|(_, body)| !self.diverges(*body));
            if let Some((_, last)) = last {
                let line = self
                    .ir
                    .source_line(*last)
                    .filter(|&line| line != 0)
                    .map(|line| self.mapped_expression_line(*last, line));
                self.operand_lines.discarded_values.dropped(line);
            }
        }
        discard_joined_value(keeps_value, result_ty, code);
    }

    /// The value class an arm's non-null value is an instance of.
    fn non_null_value_class_arm(&self, body: u32) -> Option<TypeName> {
        let logical = self.ir.logical_type(body)?;
        if logical.is_nullable() || !self.is_value_class_ty(&logical) {
            return None;
        }
        logical.obj_internal()
    }

    /// Emit one arm at the `when`'s join, answering whether it diverges. Statement emission handles
    /// both physical-void operations and explicit `Unit.INSTANCE`; semantic `Ty::Unit` alone cannot
    /// distinguish them.
    fn emit_when_arm(
        &mut self,
        body: u32,
        is_stmt: bool,
        discarded_join: bool,
        (result_ty, branch_cast, uncast_smart_casts): (Ty, Option<Ty>, bool),
        of_elvis: bool,
        code: &mut CodeBuilder,
    ) -> bool {
        // Only a join the arms meet at an erased `Object` (an arm that is not the value class): two arms
        // of the same value class keep the carrier join and its own discard.
        let value_class_owner = if discarded_join
            && branch_cast.is_none()
            && !is_stmt
            && crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&result_ty))
        {
            self.non_null_value_class_arm(body)
        } else {
            None
        };
        if is_stmt {
            self.emit(body, code);
            self.discarding_diverges(body)
        } else if discarded_join && self.emit_local_update_as_arm_value(body, result_ty, code) {
            self.diverges(body)
        } else if let Some(owner) = value_class_owner {
            // A discarded conditional's branch is coerced to `Unit` where it is produced, which
            // boxes a value class result before it is dropped.
            self.emit_value(body, code);
            let diverges = self.diverges(body);
            let carrier = self.value_ty(body);
            // An arm already at its value class (boxed into a sealed join) has nothing to box.
            if !diverges && carrier.non_null().obj_internal() != Some(owner) {
                super::value_class_adapters::emit_value_class_box_adapter(
                    self.cw, code, owner, carrier, false,
                );
            }
            diverges
        } else if let Some((target, tail, slot)) = branch_cast.and_then(|target| {
            self.statement_block_erased_tail(body, target)
                .map(|(tail, slot)| (target, tail, slot))
        }) {
            // The consumer's conversion is applied here, from the slot the call leaves.
            self.emit_statement_block_erased_tail(body, tail, code);
            let diverges = self.diverges(body);
            if !diverges {
                implicit_reference_coercion::emit(
                    self.ir.expr(body),
                    slot,
                    target,
                    None,
                    self.cw,
                    code,
                );
            }
            diverges
        } else if let Some(target) = branch_cast.filter(|target| {
            matches!(
                self.erased_reference_result(body),
                Some(
                    super::operand_representation::ErasedResult::Coerced { .. }
                        | super::operand_representation::ErasedResult::BlockValue { .. }
                )
            ) && self.value_ty(body).unboxed_primitive().is_none()
                && !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(target))
                && self.consumer_narrows_erased_result(body, *target)
        }) {
            // The consumer's conversion is applied here, from the slot the call leaves: kotlinc
            // casts a bridged call's result once, to what the consumer needs.
            let source = self.emit_consumed_operand(body, code);
            let diverges = self.diverges(body);
            if !diverges {
                implicit_reference_coercion::emit(
                    self.ir.expr(body),
                    source,
                    target,
                    None,
                    self.cw,
                    code,
                );
            }
            diverges
        } else if let Some((target, operand)) = branch_cast.and_then(|target| {
            // A consumer at the erased top writes no cast of its own, so the arm's smart cast is
            // materialized at the conditional's own type.
            let target = if crate::ir_emit::declaration_types::jvm_is_erased_top(target) {
                result_ty
            } else {
                target
            };
            // Only where the smart cast's own type is not what is asked for: the cast to it would
            // be followed by a second one.
            (uncast_smart_casts
                && !krusty::jvm::names::same_type_descriptor(self.value_ty(body), target))
            .then(|| self.uncast_for_declared_consumer(body))
            .flatten()
            .map(|operand| (target, operand))
        }) {
            // A smart cast is kotlinc's implicit cast, which its consumer materializes at its own
            // type: the arm's value is cast once, to what the conditional's consumer needs.
            let source = self.emit_consumed_operand(operand, code);
            let diverges = self.diverges(body);
            if !diverges {
                implicit_reference_coercion::emit(
                    self.ir.expr(operand),
                    source,
                    target,
                    None,
                    self.cw,
                    code,
                );
            }
            diverges
        } else {
            // kotlinc converts an arm once, from its own type to the consumer's: the elvis's
            // own-type coercion of a reference arm writes nothing.
            let (body, result_ty) = match branch_cast.and_then(|_| self.upcast_arm_operand(body)) {
                Some((operand, own)) => (operand, own),
                None => (body, result_ty),
            };
            // A nested conditional arm (`a ?: b ?: c`) takes the consumer's conversion in its own
            // arms, as kotlinc types the whole chain at the consumer's type.
            // Only an elvis's own arms pass it down: a conditional converts its branch once, after
            // the branch's own join.
            if let Some(target) = branch_cast.filter(|_| of_elvis) {
                if self
                    .conditional_distributing(body, ir_ty_to_jvm(&target), true)
                    .is_some_and(|conditional| {
                        self.ir.whens.elvises.contains_key(&conditional)
                            || self.ir.elvis_safe_call_guards.contains(&conditional)
                    })
                {
                    let distributed = self.emit_value_distributing_from(body, target, true, code);
                    let diverges = self.diverges(body);
                    if !distributed && !diverges {
                        implicit_reference_coercion::emit(
                            self.ir.expr(body),
                            result_ty,
                            target,
                            None,
                            self.cw,
                            code,
                        );
                    }
                    return diverges;
                }
            }
            let mut kept_box = false;
            let source =
                if crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&result_ty))
                    && matches!(
                        self.erased_reference_result(body),
                        Some(
                            super::operand_representation::ErasedResult::Coerced { .. }
                                | super::operand_representation::ErasedResult::SharedCell { .. }
                                | super::operand_representation::ErasedResult::SharedCellAssertion
                                | super::operand_representation::ErasedResult::Suspension,
                        )
                    )
                {
                    self.emit_consumed_operand(body, code)
                } else if let Some(boxed) = self
                    .smart_cast_box_read(body)
                    .filter(|_| !ir_ty_to_jvm(&result_ty).is_jvm_scalar())
                {
                    // A smart cast to a primitive joined at a reference result is the box it
                    // tested, as kotlinc's implicit cast leaves it: the one conversion is to the
                    // type the consumer of the join asks for.
                    kept_box = true;
                    self.emit_consumed_operand(boxed, code)
                } else if crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(
                    &result_ty,
                )) && self.emit_erased_suspension_result(
                    body,
                    Ty::obj("java/lang/Object"),
                    code,
                ) {
                    // A join that erases to `Object` takes a suspension point's result as it
                    // is: kotlinc narrows it only for a consumer that needs a narrower type.
                    Ty::obj("java/lang/Object")
                } else {
                    self.emit_value(body, code);
                    self.value_ty(body)
                };
            if let (true, Some(target)) = (kept_box, branch_cast) {
                self.adapt_physical_operand_for(body, source, target, code);
                return self.diverges(body);
            }
            // A branch whose conversion to the consumer is written here converts straight from its
            // own type: kotlinc has no step to the join's type between a reference and its
            // consumer's, whose cast would only name a supertype of both.
            // A consumer at the erased top (a suspend body's result) is written no conversion: the
            // arm still converts to the join.
            let own_type = branch_cast.is_some_and(|target| {
                !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&target))
            }) && source.is_reference()
                && result_ty.is_reference();
            let arm_ty = if own_type { source } else { result_ty };
            self.adapt_physical_operand_for(body, source, arm_ty, code);
            self.cast_reified_branch(body, result_ty, code);
            let diverges = self.diverges(body);
            // From its own type a branch already is the consumer's where that type names it, as a
            // value class's box does for an interface it implements.
            if let (Some(target), false) = (
                branch_cast.filter(|&target| {
                    !own_type
                        || matches!(
                            self.reference_coercion(arm_ty, target),
                            operand_representation::ReferenceCoercion::Cast(_)
                        )
                }),
                diverges,
            ) {
                implicit_reference_coercion::emit(
                    self.ir.expr(body),
                    self.distributed_branch_source(body, arm_ty),
                    target,
                    None,
                    self.cw,
                    code,
                );
            }
            diverges
        }
    }

    /// The arm a conditional's own-type coercion wraps, with its own type, when the coercion only
    /// widens one reference to another and the consumer converts the arm itself.
    fn upcast_arm_operand(&self, body: u32) -> Option<(u32, Ty)> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(body)
        else {
            return None;
        };
        let raw_own = self.value_ty(arg);
        let own = ir_ty_to_jvm(&raw_own);
        let coerced = ir_ty_to_jvm(&stored_value_ty(type_operand));
        if !self.plain_coercion(body)
            || self.is_carried_value(type_operand)
            || self.is_carried_value(raw_own)
            || !own.is_reference()
            || own == Ty::Null
            || !coerced.is_reference()
            || krusty::jvm::names::same_type_descriptor(own, coerced)
            || self.erased_reference_result(arg).is_some()
            || self.erased_results.contains(&arg)
        {
            return None;
        }
        let upcast = crate::ir_emit::declaration_types::jvm_is_erased_top(coerced)
            || own
                .obj_internal()
                .zip(coerced.obj_internal())
                .is_some_and(|(class, ancestor)| {
                    crate::member_dispatch::inherits(
                        self.dispatch_classifiers.as_ref(),
                        class,
                        ancestor,
                    )
                    .unwrap_or(false)
                });
        upcast.then_some((arg, raw_own))
    }

    /// An elvis as kotlinc's `JvmSafeCallChainFoldingLowering.foldElvis` rebuilds it: the left
    /// value's branch first, `when { tmp != null -> tmp; else -> rhs }`. Its null test jumps to the
    /// right side and the left value falls through — `ifnull R; <lhs>; goto E; R: <rhs>; E:`.
    /// Where the left value needs no conversion, `NegatedJumpsMethodTransformer` turns the jump over
    /// the `goto` into `ifnonnull E`, the layout the written null-first order would give.
    ///
    /// The right side's branch is the fold's `irTrue` condition at the elvis's own position, which
    /// `visitConst` marks on a `nop` as every Boolean constant: the right side's line therefore
    /// starts after the `pop` the temporary's elimination puts at the null target, never on it.
    /// The line the elvis chain starts on when `expression` is the safe-call guard its last link
    /// folded into, else `0`.
    fn folded_chain_line(&self, expression: u32) -> u32 {
        match self.ir.expr(expression) {
            IrExpr::When {
                origin: krusty::ir::IrWhenOrigin::SafeCallGuard { chain_line, .. },
                ..
            } => *chain_line,
            _ => 0,
        }
    }

    /// Whether `value` is the next link of an elvis chain, through the conversions and the block
    /// that declares its temporary.
    fn is_elvis_chain_link(&self, mut value: u32) -> bool {
        loop {
            if self.ir.whens.elvis_chain_links.contains(&value)
                || self.folded_chain_line(value) != 0
            {
                return true;
            }
            match self.ir.expr(value) {
                IrExpr::TypeOp { arg, .. } => value = *arg,
                IrExpr::Block {
                    value: Some(inner), ..
                } => value = *inner,
                _ => return false,
            }
        }
    }

    fn emit_folded_elvis(
        &mut self,
        expression: u32,
        line: u32,
        (null_test, rhs, lhs): (u32, u32, u32),
        emission: Emission,
        code: &mut CodeBuilder,
    ) {
        let null_path = code.new_label();
        // A null test folded to a constant `true` jumps unconditionally, and the left value is dead.
        let always_null = self.emit_when_condition(null_test, null_path, true, code);
        let diverges = always_null
            || self.emit_when_arm(
                lhs,
                emission.is_stmt,
                emission.discarded_join,
                (
                    emission.result_ty,
                    emission.branch_cast,
                    emission.uncast_smart_casts,
                ),
                true,
                code,
            );
        if diverges {
            code.record_dead_goto(emission.end, null_path);
        } else {
            code.goto(emission.end);
        }
        self.bind(null_path, code);
        code.restore_stack(&emission.entry_stack);
        if line != 0 {
            self.mark_expression_line(expression, line, code);
            code.nop();
        }
        let _ = self.emit_when_arm(
            rhs,
            emission.is_stmt,
            emission.discarded_join,
            (
                emission.result_ty,
                emission.branch_cast,
                emission.uncast_smart_casts,
            ),
            true,
            code,
        );
        self.bind(emission.end, code);
        land_joined_value(
            emission.is_stmt,
            &emission.entry_stack,
            emission.result_ty,
            code,
        );
    }
}
