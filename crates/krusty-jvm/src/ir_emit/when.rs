//! `when` expressions (and every `if` the frontend lowers to one): their recorded result types,
//! JVM integer switches, and the chain of conditional branches.

use super::*;

mod java_hash_map;
#[cfg(test)]
mod result_tests;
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
fn land_joined_value(is_stmt: bool, entry_height: u16, result_ty: Ty, code: &mut CodeBuilder) {
    if !is_stmt && !code.is_dead() {
        code.set_stack(entry_height + slot_words(result_ty));
    }
}

/// The merge contract shared by every emitted case body.
pub(super) struct Emission {
    is_stmt: bool,
    result_ty: Ty,
    entry_height: u16,
    end: Label,
    terminal_target: Option<Label>,
}

impl Emission {
    pub(super) fn new(
        is_stmt: bool,
        result_ty: Ty,
        entry_height: u16,
        end: Label,
        terminal_target: Option<Label>,
    ) -> Self {
        Self {
            is_stmt,
            result_ty,
            entry_height,
            end,
            terminal_target,
        }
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

    /// A safe call's guard laid out as kotlinc writes it: `ifnull` to the null path, the selector
    /// falling through — `aload t; ifnull N; <selector>; goto E; N: <null result>; E:`. A guard
    /// inside a chain (see `link_safe_call_chain`) jumps to the chain's null exit and leaves
    /// its selector's value for the next guard.
    pub(super) fn emit_safe_call_guard(
        &mut self,
        expression: u32,
        (guard, null_result, selector): (u32, u32, u32),
        emission: Emission,
        code: &mut CodeBuilder,
    ) {
        let exit = self.safe_call_null_exits.remove(&expression);
        let null_path = exit.map_or_else(|| code.new_label(), |(label, _)| label);
        // A guard folded to a constant `null` receiver jumps unconditionally: the selector is dead
        // and is not laid down, as `emit_when` treats a constant-false arm.
        let always_null = self.emit_cond_branch(guard, null_path, true, code);
        let emit_arm =
            |emitter: &mut Self, arm: u32, after_diverging: bool, code: &mut CodeBuilder| {
                if emission.is_stmt {
                    // A discarded value is never materialized: its implicit conversion (boxing into the
                    // safe call's nullable result) is not written, and a discarded constant is nothing
                    // at all, not a push and a `pop`.
                    let mut arm = arm;
                    while let IrExpr::TypeOp {
                        op: IrTypeOp::ImplicitCoercion,
                        arg,
                        ..
                    } = emitter.ir.expr(arm)
                    {
                        arm = *arg;
                    }
                    match emitter.ir.expr(arm) {
                        // kotlinc still visits the constant, marking its line, and its optimizer leaves
                        // a `nop` where it removes the constant and its `pop`. The `nop` survives only
                        // where that line is new, after an inlined selector. After a selector that
                        // diverges, the label of that mark is dead code kotlinc removes: the null path
                        // keeps neither the line nor the `nop`.
                        IrExpr::Const(_) if after_diverging => {}
                        IrExpr::Const(_) => {
                            emitter.mark_expression_start(arm, code);
                            code.nop();
                        }
                        IrExpr::UnitInstance => {}
                        _ => emitter.emit(arm, code),
                    }
                    emitter.discarding_diverges(arm)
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
        let non_null_local = match self.ir.expr(guard) {
            IrExpr::PrimitiveBinOp {
                op: IrBinOp::Eq,
                lhs,
                rhs,
                ..
            } if matches!(self.ir.expr(*rhs), IrExpr::Const(IrConst::Null)) => {
                match self.ir.expr(*lhs) {
                    IrExpr::GetValue(local) => Some(*local),
                    _ => None,
                }
            }
            _ => None,
        };
        let enclosing_safe_call_selector =
            self.active_safe_call_selector
                .replace(super::safe_calls::ActiveSafeCallSelector {
                    expression: selector_boundary,
                    non_null_local,
                });
        let selector_diverges = always_null || emit_arm(self, selector, false, code);
        self.active_safe_call_selector = enclosing_safe_call_selector;
        if matches!(exit, Some((_, false))) {
            return;
        }
        if !selector_diverges {
            if self.inside_condition
                && crate::line_numbers::realizes_inlined_call(self.ir, selector_boundary)
            {
                // In a condition the safe-call join resumes on the caller's line. Keep that
                // mark at the jump, after the inline frame's provisional resumption nop.
                let line = code.line_marks().last().map(|&(_, line)| line);
                if let Some(line) = line {
                    code.resume_inlined_line_after_trailing_nop(line);
                }
            }
            code.goto(emission.end);
        }
        self.bind(null_path, code);
        // A chain's inner guards jumped here before its later receiver temporaries were stored.
        if let Some(temporaries) = self.safe_call_exit_temporaries.remove(&null_path) {
            self.unassigned_values.extend(temporaries);
        }
        code.set_stack(emission.entry_height);
        let _ = emit_arm(self, null_result, selector_diverges, code);
        self.bind(emission.end, code);
        land_joined_value(
            emission.is_stmt,
            emission.entry_height,
            emission.result_ty,
            code,
        );
    }
}

impl Emitter<'_> {
    /// kotlinc's `castForReified`: a `when` materializes each branch at its own type, and a branch
    /// whose class already is that type still casts to it when the branch's type names a reified
    /// type parameter (`PromisedValue.materializeAt`). A call that inlines the body specializes the
    /// branch's own cast to the type argument, and the join still sees the erasure in every branch.
    /// `StackValue.coerce` casts to no `Object`, and the redundant-cast pass keeps these casts only
    /// in a method that still holds a reified-operation marker, as kotlinc's does.
    fn cast_reified_branch(&mut self, branch: u32, result_ty: Ty, code: &mut CodeBuilder) {
        if code.is_dead() || !result_ty.is_reference() {
            return;
        }
        let reified = self
            .ir
            .logical_type(branch)
            .is_some_and(|ty| crate::reified_operations::names_reified_type_parameter(self.ir, ty));
        let class = krusty::jvm::names::instanceof_internal_name(result_ty);
        let branch_class = krusty::jvm::names::instanceof_internal_name(self.uncoerced_ty(branch));
        if reified && class != "java/lang/Object" && class == branch_class {
            let class = self.cw.class_ref(&class);
            code.checkcast(class);
        }
    }

    /// The class `expression` leaves before the coercion from a generic call's erased result to
    /// its substituted type, which kotlinc materializes as a branch's own `coerce`.
    fn uncoerced_ty(&self, expression: u32) -> Ty {
        match self.ir.expr(expression) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.ir.physical_type(*arg),
            _ => None,
        }
        .unwrap_or_else(|| self.value_ty(expression))
    }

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
            && self.switch_plan(branches).is_some()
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
        let entry_height = code.stack_height().max(0) as u16;
        let has_else = branches.iter().any(|(c, _)| c.is_none());
        let exhaustive_result = self.ir.whens.exhaustive.get(&expression).copied();
        // A no-`else` or `Unit` `when` is a statement, so nothing reaches the stack at `end`.
        let result_ty = self.when_value_ty(expression);
        let is_stmt =
            (!has_else && exhaustive_result.is_none()) || result_ty == Ty::Unit || discarded;
        let enclosing_terminal_target = self.terminal_statement_target.take();
        if self.emit_safe_call_when(
            expression,
            branches,
            Emission::new(is_stmt, result_ty, entry_height, end, None),
            code,
        ) {
            return;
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
        if self.emit_erased_any_safe_cast(expression, branches, code) {
            discard_joined_value(discarded, result_ty, code);
            return;
        }
        // A `when` comparing ONE Int, Char or String local against constants is a JVM switch in kotlinc, not a chain
        // of comparisons. Everything above (the result type, the statement/value decision, the entry
        // height) applies unchanged; only the dispatch differs.
        if let Some(mut plan) = self.switch_plan(branches) {
            let (is_stmt, result_ty, keeps_value, terminal_target) =
                if discarded && exhaustive && result_ty == Ty::Unit {
                    (false, Ty::obj("kotlin/Unit"), !keeps_unit, None)
                } else {
                    (is_stmt, result_ty, keeps_value, terminal_target)
                };
            if !has_else && exhaustive_result.is_some() {
                plan.no_branch_matched = Some(self.ir.whens.source_lines.get(&expression).copied());
            }
            self.emit_switch(
                &plan,
                Emission::new(is_stmt, result_ty, entry_height, end, terminal_target),
                code,
            );
            if terminal_target.is_none() {
                land_joined_value(is_stmt, entry_height, result_ty, code);
            }
            discard_joined_value(keeps_value, result_ty, code);
            return;
        }
        // kotlinc's `visitWhen` marks a source `when`'s own line and writes a `nop` on it before
        // the first branch, so a debugger stops on the `when` line. The nop survives only where a
        // debug point needs it, as every nop does.
        // Every other `when`, an `if` included, still marks its own line there: a condition on a
        // later line marks that one at the same offset, and both entries stay.
        if let Some(&line) = self.ir.whens.source_lines.get(&expression) {
            code.mark_line(line);
            code.nop();
        } else {
            self.mark_line_before_operands(expression, code);
        }
        if let [(Some(null_test), rhs), (None, lhs)] = branches {
            if let Some(&line) = self.ir.whens.elvises.get(&expression) {
                self.emit_folded_elvis(
                    expression,
                    line,
                    (*null_test, *rhs, *lhs),
                    Emission::new(is_stmt, result_ty, entry_height, end, None),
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
                        code.set_stack(entry_height);
                        continue;
                    }
                    if !self.emit_when_arm(*body, is_stmt, result_ty, code) {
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
                        if !falls_into_end {
                            code.goto(end);
                        }
                    }
                    self.bind(next, code);
                    // `next` is reached only via the conditional jump above, where the stack is back at the
                    // pre-branch baseline — reset the linear counter (the just-emitted branch body left its
                    // value on the counter, but not on this control path).
                    code.set_stack(entry_height);
                }
                None => {
                    // The else is last — it falls through to `end` (no goto needed).
                    let _ = self.emit_when_arm(*body, is_stmt, result_ty, code);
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
        land_joined_value(is_stmt, entry_height, result_ty, code);
        discard_joined_value(keeps_value, result_ty, code);
    }

    /// Emit one arm at the `when`'s join, answering whether it diverges. Statement emission handles
    /// both physical-void operations and explicit `Unit.INSTANCE`; semantic `Ty::Unit` alone cannot
    /// distinguish them.
    fn emit_when_arm(
        &mut self,
        body: u32,
        is_stmt: bool,
        result_ty: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        if is_stmt {
            self.emit(body, code);
            self.discarding_diverges(body)
        } else {
            self.emit_value(body, code);
            self.adapt_physical_operand_for(body, self.value_ty(body), result_ty, code);
            self.cast_reified_branch(body, result_ty, code);
            self.diverges(body)
        }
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
        if !always_null && !self.emit_when_arm(lhs, emission.is_stmt, emission.result_ty, code) {
            code.goto(emission.end);
        }
        self.bind(null_path, code);
        code.set_stack(emission.entry_height);
        if line != 0 {
            self.mark_expression_line(expression, line, code);
            code.nop();
        }
        let _ = self.emit_when_arm(rhs, emission.is_stmt, emission.result_ty, code);
        self.bind(emission.end, code);
        land_joined_value(
            emission.is_stmt,
            emission.entry_height,
            emission.result_ty,
            code,
        );
    }
}
