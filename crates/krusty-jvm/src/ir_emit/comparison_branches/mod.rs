//! JVM emission of a comparison (`<`, `<=`, `>`, `>=`, `==`, `!=`, `===`, `!==`) in value position
//! and as a condition: the null, identity, structural and numeric forms share one classifier, and
//! the instruction that decides each of them carries the comparison's own source line, as kotlinc's
//! `BooleanComparison`, `BooleanNullCheck` and `Intrinsics.areEqual` call mark it.

use super::*;
use krusty::ir::ExprId;

mod primitive_to_object;
mod unsigned_equality;

/// A comparison's operator, operands, and the equality mode an `==`/`!=` was checked with.
#[derive(Clone, Copy)]
struct ComparisonParts {
    op: IrBinOp,
    lhs: ExprId,
    rhs: ExprId,
    mode: Option<krusty::ir::EqualityMode>,
}

/// The comparison being emitted.
#[derive(Clone, Copy, Default)]
pub(super) struct CurrentComparison {
    /// The comparison and its source line. The jump carries that line, mapped when the comparison
    /// is a copied inline expression.
    line: Option<(ExprId, u32)>,
    /// The comparison is a whole operand of a source `&&`/`||`.
    pub(super) is_short_circuit_operand: bool,
}

impl CurrentComparison {
    /// The comparison and its line, when it has one of its own.
    pub(super) fn own_line(self) -> Option<(ExprId, u32)> {
        self.line.filter(|&(_, line)| line != 0)
    }
}

/// How a comparison's caller consumes its Boolean result.
#[derive(Clone, Copy)]
pub(super) enum ComparisonConsumer {
    /// Branch to `target` when the comparison equals `jump_when_true`.
    Branch { target: Label, jump_when_true: bool },
    /// Discard the comparison result after evaluating its operands.
    Discard,
}
impl Emitter<'_> {
    /// Whether emitting a comparison introduces non-linear JVM control flow in its subtree.
    ///
    /// This is a physical realization decision: the recorded equality mode determines whether a
    /// checked equality materializes through a branch, while child expressions retain their own
    /// control-flow classification.
    pub(super) fn comparison_emits_control_flow(&self, expression: ExprId) -> bool {
        use IrBinOp::*;
        match self.ir.expr(expression) {
            IrExpr::Equality { op, mode, lhs, rhs } => {
                self.unsigned_mixed_equality_branches(*op, *lhs, *rhs)
                    || (*mode != krusty::ir::EqualityMode::Structural
                        && !self.primitive_equality_uses_erased_wrapper(Some(*mode), *lhs, *rhs)
                        && matches!(op, Eq | Ne)
                        && self.value_ty(*lhs).is_jvm_scalar())
                    || (*mode == krusty::ir::EqualityMode::Structural
                        && matches!(op, Eq | Ne)
                        && self.is_primitive_to_object_comparison(*lhs, *rhs))
                    || (matches!(op, Eq | Ne)
                        && (matches!(self.ir.expr(*lhs), IrExpr::Const(IrConst::Null))
                            || matches!(self.ir.expr(*rhs), IrExpr::Const(IrConst::Null))))
                    || self.is_class_value_equality(*op, *lhs, *rhs)
                    || self.emits_control_flow(*lhs)
                    || self.emits_control_flow(*rhs)
            }
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => {
                (matches!(op, Lt | Le | Gt | Ge | Eq | Ne) && self.value_ty(*lhs).is_jvm_scalar())
                    || matches!(op, RefEq | RefNe)
                    || (matches!(op, Eq | Ne)
                        && (matches!(self.ir.expr(*lhs), IrExpr::Const(IrConst::Null))
                            || matches!(self.ir.expr(*rhs), IrExpr::Const(IrConst::Null))))
                    || self.emits_control_flow(*lhs)
                    || self.emits_control_flow(*rhs)
            }
            other => panic!("comparison control-flow query received {other:?}"),
        }
    }

    /// Whether realizing this source `==`/`!=` stores an operand to a temporary: a primitive on
    /// the right of `PrimitiveToObjectComparison`, or the right operand of a boxed-left unsigned
    /// comparison that is not reloaded in place. Every other realization keeps its operands on
    /// the stack and branches only within itself.
    pub(super) fn equality_stores_operand(&self, expression: ExprId) -> bool {
        let IrExpr::Equality { op, mode, lhs, rhs } = *self.ir.expr(expression) else {
            return false;
        };
        if !matches!(op, IrBinOp::Eq | IrBinOp::Ne) || mode == krusty::ir::EqualityMode::Ieee754 {
            return false;
        }
        if self.unsigned_mixed_equality_stores(lhs, rhs) {
            return true;
        }
        let null_operand = [lhs, rhs]
            .iter()
            .any(|&operand| matches!(self.ir.expr(operand), IrExpr::Const(IrConst::Null)));
        mode == krusty::ir::EqualityMode::Structural
            && !null_operand
            && self.primitive_to_object_stores(lhs, rhs)
    }

    /// Mark the comparison's line at the instruction that decides it, after its operands.
    ///
    /// kotlinc marks the comparison expression's line right before the deciding instruction on every
    /// form: the jump of `BooleanComparison` (numeric and reference identity) and `BooleanNullCheck`
    /// (`ifnull`/`ifnonnull`), and the `Intrinsics.areEqual` call of structural equality. An operand
    /// on a later line therefore never leaves its own line on that instruction. A comparison with no
    /// line of its own returns to the enclosing statement's line instead, when an operand marked one.
    /// A copied inline comparison uses the same mapped line as its operands, so a jump the constant
    /// folder removes shares that line and does not survive as its own `nop`.
    pub(super) fn mark_comparison_decision(&mut self, operands: &[ExprId], code: &mut CodeBuilder) {
        if let Some((expression, line)) = self.comparison.own_line() {
            self.mark_expression_line(expression, line, code);
        } else {
            self.return_to_statement_line(operands, code);
        }
    }

    /// Put the enclosing statement's line back after operands that carried a line of their own —
    /// the same "return to the statement's line" the `putfield` of a field store gets.
    pub(super) fn return_to_statement_line(&self, operands: &[ExprId], code: &mut CodeBuilder) {
        let Some(line) = self.statement_line else {
            return;
        };
        if operands
            .iter()
            .any(|&operand| self.ir.source_line(operand).is_some())
        {
            code.mark_line(line);
        }
    }

    /// A comparison in value position: its Boolean result on the operand stack.
    pub(super) fn emit_comparison(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        // A negation of a negation is the operand itself, and a negation of an equality or inequality
        // flips the comparison (`!(a != b)` -> `a == b`, `!(a == b)` -> `a != b`): kotlinc's `Not`
        // flips the sense of its operand's jump, so value-position negations fold directly.
        if let Some(inner) = self.ir.negated_operand(expression) {
            if let Some(operand) = self.ir.negated_operand(inner) {
                self.emit_value(operand, code);
                return;
            }
            if let Some((op, lhs, rhs, mode)) = self.negated_equality_parts(inner) {
                self.at_comparison_line(inner, |this| {
                    this.emit_comparison_value(op, lhs, rhs, mode, code)
                });
                return;
            }
        }
        // A negated `&&`/`||` jumps on its operands with the opposite sense, straight to the two
        // constants, as kotlinc's `Not` does over a short circuit; its Boolean is never
        // materialized first.
        if let Some(operand) = self.ir.negated_operand(expression) {
            if self.short_circuit_operands(operand).is_some() {
                self.at_comparison_line(expression, |this| {
                    // kotlinc's `Not` marks its own line and then its operand's before it jumps,
                    // after the value's start had marked both: the rows repeat at the same
                    // instruction.
                    if let Some(line) = this.ir.source_line(operand) {
                        this.mark_expression_line(operand, line, code);
                    }
                    if let Some(line) = this.ir.source_line(expression) {
                        this.mark_expression_line(expression, line, code);
                    }
                    let operand_true = code.new_label();
                    let _ = this.emit_cond_branch(operand, operand_true, true, code);
                    this.materialize_cmp_bool(operand_true, code);
                });
                return;
            }
        }
        // A negation in value position is kotlinc's `Not` over its operand's Boolean:
        // `ifne F; iconst_1; goto E; F: iconst_0; E:`. The operand's own jump targets that
        // materialization directly, so the optimizer can thread a constant into the `ifne`.
        if let Some(operand) = self.ir.negated_operand(expression) {
            // `!(a == b)` of a generated floating-property equality is `compare(a, b) != 0`: one
            // materialization, not the equality's own and a second for the `Not`.
            if self.emit_negated_floating_property_equals(operand, code) {
                return;
            }
            self.at_comparison_line(expression, |this| {
                this.emit_value_with_pre_unbox_line(operand, Some(expression), code);
                this.mark_comparison_decision(&[operand], code);
                this.negate_material_bool(code);
            });
            return;
        }
        let (op, lhs, rhs, mode) = self.comparison_parts(expression);
        self.at_comparison_line(expression, |this| {
            this.emit_comparison_value(op, lhs, rhs, mode, code)
        });
    }

    /// A comparison as a condition: one fused branch to `target`, taken when its result is `jt`.
    /// `short_circuit_operand` says that it is a whole operand of a source `&&`/`||`.
    pub(super) fn emit_comparison_branch(
        &mut self,
        expression: ExprId,
        target: Label,
        jt: bool,
        short_circuit_operand: bool,
        code: &mut CodeBuilder,
    ) {
        let (op, lhs, rhs, mode) = self.comparison_parts(expression);
        self.at_comparison_line(expression, |this| {
            this.comparison.is_short_circuit_operand = short_circuit_operand;
            this.emit_compare_branch(ComparisonParts { op, lhs, rhs, mode }, target, jt, code)
        });
    }

    /// Evaluate a comparison in statement position, discarding its Boolean without branching.
    pub(super) fn emit_discarded_comparison(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        let (op, lhs, rhs, mode) = self.comparison_parts(expression);
        self.at_comparison_line(expression, |this| {
            if matches!(op, IrBinOp::Eq | IrBinOp::Ne)
                && this.emit_unsigned_mixed_equality_discard(lhs, rhs, code)
            {
                return;
            }
            if this.emit_non_structural_compare(
                ComparisonParts { op, lhs, rhs, mode },
                ComparisonConsumer::Discard,
                code,
            ) {
                return;
            }
            this.emit_structural_equality(lhs, rhs, code);
            if !code.is_dead() {
                code.pop();
            }
        });
    }

    fn comparison_parts(
        &self,
        expression: ExprId,
    ) -> (IrBinOp, ExprId, ExprId, Option<krusty::ir::EqualityMode>) {
        match *self.ir.expr(expression) {
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => (op, lhs, rhs, None),
            IrExpr::Equality { op, mode, lhs, rhs } => (op, lhs, rhs, Some(mode)),
            ref other => panic!("a comparison is a primitive binary operation, not {other:?}"),
        }
    }

    fn negated_equality_parts(
        &self,
        expression: ExprId,
    ) -> Option<(IrBinOp, ExprId, ExprId, Option<krusty::ir::EqualityMode>)> {
        let flip = |op| match op {
            IrBinOp::Eq => IrBinOp::Ne,
            IrBinOp::Ne => IrBinOp::Eq,
            IrBinOp::RefEq => IrBinOp::RefNe,
            IrBinOp::RefNe => IrBinOp::RefEq,
            _ => unreachable!("equality operator expected"),
        };
        match *self.ir.expr(expression) {
            IrExpr::Equality {
                op: op @ (IrBinOp::Eq | IrBinOp::Ne),
                mode,
                lhs,
                rhs,
            } => Some((flip(op), lhs, rhs, Some(mode))),
            IrExpr::PrimitiveBinOp {
                op: op @ (IrBinOp::Eq | IrBinOp::Ne | IrBinOp::RefEq | IrBinOp::RefNe),
                lhs,
                rhs,
                ..
            } => Some((flip(op), lhs, rhs, None)),
            _ => None,
        }
    }

    /// Emit `expression`'s comparison with its own source line as the one its jump carries.
    ///
    /// kotlinc's `BooleanComparison` marks the comparison call's line (`markLineNumber(expression)`)
    /// right before the jump instruction, after its operands have marked theirs. A comparison
    /// without a line of its own leaves the enclosing statement's in effect instead (see
    /// `emit_numeric_compare_branch`).
    fn at_comparison_line<R>(
        &mut self,
        expression: ExprId,
        emit: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let line = self
            .ir
            .source_line(expression)
            .map(|line| (expression, line));
        let current = CurrentComparison {
            line,
            is_short_circuit_operand: false,
        };
        let outer = std::mem::replace(&mut self.comparison, current);
        let result = emit(self);
        self.comparison = outer;
        result
    }

    fn emit_comparison_value(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
        mode: Option<krusty::ir::EqualityMode>,
        code: &mut CodeBuilder,
    ) {
        // kotlinc's `Ieee754Equals` produces its Boolean itself, and `!=` is `Not` over it.
        // A recorded mode is the checker's decision. Storage types after inline substitution do
        // not choose again.
        let ieee = match mode {
            Some(krusty::ir::EqualityMode::Ieee754) => true,
            Some(krusty::ir::EqualityMode::Structural | krusty::ir::EqualityMode::Primitive) => {
                false
            }
            None => matches!(op, IrBinOp::Eq | IrBinOp::Ne) && self.is_ieee754_equality(lhs, rhs),
        };
        if matches!(op, IrBinOp::Eq | IrBinOp::Ne) && ieee {
            self.emit_ieee754_equals(lhs, rhs, code);
            if op == IrBinOp::Ne {
                self.negate_material_bool(code);
            }
            return;
        }
        if matches!(op, IrBinOp::Eq | IrBinOp::Ne)
            && self.emit_unsigned_mixed_equality_value(op, lhs, rhs, code)
        {
            return;
        }
        let f = code.new_label();
        // Every comparison that needs a conditional branch goes through the same classifier and
        // operand emitter used by `if`/`while`/`when`. Value position merely supplies a false target
        // and materializes the resulting 0/1. This is intentionally one semantic path: keeping separate
        // null/reference/numeric case tables here previously let zero-left ordering acquire a different
        // node-shape rule depending on whether the comparison happened to be an `if` condition.
        let parts = ComparisonParts { op, lhs, rhs, mode };
        if self.emit_non_structural_compare_branch(parts, f, false, code) {
            self.materialize_cmp_bool(f, code);
            return;
        }

        // The shared emitter returns false only for structural equality between two non-null
        // references. `Intrinsics.areEqual` already produces the Boolean value kotlinc returns in value
        // position; `!=` is kotlinc's `Not` over it, which materializes the negation with a branch.
        self.emit_structural_equality(lhs, rhs, code);
        if op == IrBinOp::Ne {
            self.negate_material_bool(code);
        }
    }

    /// Whether `operand`'s type names an enum class or an enum entry subclass (kotlinc's
    /// `isEnumValue`), nullable or not.
    pub(super) fn is_enum_value(&self, operand: ExprId) -> bool {
        let Some(classifier) = self.value_ty(operand).non_null().obj_internal() else {
            return false;
        };
        self.classifiers
            .classifier(classifier)
            .is_some_and(|classifier| classifier.is_enum())
            || self
                .ir
                .class_id_by_name(classifier)
                .is_some_and(|id| self.ir.classes[id as usize].is_enum_entry)
    }

    /// `==`/`!=` between two class literals (`a::class == b::class`, `x::class == String::class`):
    /// kotlinc's `Equals` compares their `java.lang.Class` tokens by reference instead of calling
    /// `Intrinsics.areEqual` on two `KClass` wrappers (`isClassValue`).
    fn is_class_value_equality(&self, op: IrBinOp, lhs: ExprId, rhs: ExprId) -> bool {
        matches!(op, IrBinOp::Eq | IrBinOp::Ne)
            && self.is_class_value(lhs)
            && self.is_class_value(rhs)
    }

    /// Emit `!(a == b)` for a generated, non-null `Float`/`Double` property equality as
    /// `<Box>.compare(a, b) != 0`. Returns false when `operand` is any other expression.
    fn emit_negated_floating_property_equals(
        &mut self,
        operand: ExprId,
        code: &mut CodeBuilder,
    ) -> bool {
        let IrExpr::Call { callee, args, .. } = self.ir.expr(operand) else {
            return false;
        };
        let krusty::ir::Callee::Intrinsic {
            operation: krusty::ir::IrIntrinsic::GeneratedPropertyEquals { ty },
            ..
        } = &**callee
        else {
            return false;
        };
        let scalar = ty.non_null();
        if ty.is_nullable() || !matches!(scalar, Ty::Float | Ty::Double) {
            return false;
        }
        let [left, right] = args.as_slice() else {
            return false;
        };
        let (left, right) = (*left, *right);
        self.emit_value(left, code);
        self.emit_value(right, code);
        self.mark_comparison_decision(&[left, right], code);
        let (owner, descriptor) = match scalar {
            Ty::Float => ("java/lang/Float", "(FF)I"),
            _ => ("java/lang/Double", "(DD)I"),
        };
        let method = self.cw.methodref(owner, "compare", descriptor);
        code.invokestatic(method, (slot_words(scalar) * 2) as i32, 1);
        let equal = code.new_label();
        code.ifeq(equal);
        self.materialize_cmp_bool(equal, code);
        true
    }

    /// Negate the Boolean on the operand stack as kotlinc's `Not` materializes it:
    /// `ifne F; iconst_1; goto E; F: iconst_0; E:`.
    pub(super) fn negate_material_bool(&mut self, code: &mut CodeBuilder) {
        let f = code.new_label();
        code.ifne(f);
        self.materialize_cmp_bool(f, code);
    }

    /// `==`/`!=` between two non-null `Float`s or two non-null `Double`s: kotlinc's `Ieee754Equals`
    /// on primitives. Identity (`===`) compares the primitives directly and is not this operation.
    fn is_ieee754_equality(&self, lhs: ExprId, rhs: ExprId) -> bool {
        let left = self.value_ty(lhs);
        matches!(left, Ty::Float | Ty::Double) && self.value_ty(rhs) == left
    }

    /// Put kotlinc's `Ieee754Equals` result for two primitive operands on the operand stack.
    ///
    /// The intrinsic marks the comparison's line before its `fcmpg`/`dcmpg` and always materializes
    /// the Boolean (`ifne F; iconst_1; goto E; F: iconst_0; E:`); a condition then branches on it.
    fn emit_ieee754_equals(&mut self, lhs: ExprId, rhs: ExprId, code: &mut CodeBuilder) {
        self.emit_comparison_operands(lhs, rhs, code);
        self.mark_comparison_decision(&[lhs, rhs], code);
        if self.value_ty(lhs) == Ty::Double {
            code.dcmpg();
        } else {
            code.fcmpg();
        }
        self.negate_material_bool(code);
    }

    /// Tail of a value-position comparison: the caller has emitted a conditional branch to `f` taken
    /// exactly when the comparison is FALSE. Fall through to `iconst_1`, jump over the `iconst_0` the
    /// `f` arm pushes — kotlinc's polarity (`if_icmpne; iconst_1; goto; iconst_0`), which keeps the
    /// null, referential and numeric arms byte-identical to it at no extra instruction cost.
    pub(super) fn materialize_cmp_bool(&mut self, f: Label, code: &mut CodeBuilder) {
        // The branch popped its operands — this is the height on BOTH merge paths (the `f` branch and
        // the fall-through). The 0/1 booleans below each leave exactly one value, so the tracker must be
        // reset to this height at `bind(f)`; otherwise the linear counter carries the fall-through's
        // `push 1` past the `goto`, drifting `cur_stack` +1 (harmless for max_stack, but it makes
        // `stack_height()` over-report, which the branchy-inline baseline check relies on).
        let merged = code.stack_snapshot();
        let end = code.new_label();
        code.push_int(1, self.cw);
        code.goto(end);
        self.bind(f, code);
        code.restore_stack(&merged);
        code.push_int(0, self.cw);
        self.bind(end, code);
    }

    /// Emit the comparison `lhs <op> rhs` directly as a single conditional jump to `target`, taken when
    /// the comparison's result equals `jt` — no 0/1 boolean is materialized. Mirrors `emit_comparison_value`'s
    /// operand/3-way/null/ref handling but ends in one fused branch with the right polarity.
    fn emit_compare_branch(
        &mut self,
        parts: ComparisonParts,
        target: Label,
        jt: bool,
        code: &mut CodeBuilder,
    ) {
        let ComparisonParts { op, lhs, rhs, .. } = parts;
        if matches!(op, IrBinOp::Eq | IrBinOp::Ne)
            && self.emit_unsigned_mixed_equality_branch(op, lhs, rhs, target, jt, code)
        {
            return;
        }
        if self.emit_non_structural_compare_branch(parts, target, jt, code) {
            return;
        }

        // The shared classifier leaves only non-null structural `==`/`!=` here. Unlike value position,
        // a condition must consume `Intrinsics.areEqual` with one final branch; the comparison's
        // requested polarity determines whether equality means taking or skipping the target.
        debug_assert!(matches!(op, IrBinOp::Eq | IrBinOp::Ne));
        self.emit_structural_equality(lhs, rhs, code);
        if (op == IrBinOp::Eq) == jt {
            code.ifne(target);
        } else {
            code.ifeq(target);
        }
    }

    /// Emit every comparison except non-null structural reference equality as a branch.
    ///
    /// Returning `false` is a deliberately narrow contract: both operands are non-null references and
    /// `op` is `==`/`!=`, so the caller must emit `Intrinsics.areEqual` in the form appropriate to its
    /// consumer. All null, identity and numeric classification lives here so comparison semantics cannot
    /// drift based on whether an identical IR node is consumed as a Boolean value, discarded, or used
    /// as control flow.
    fn emit_non_structural_compare_branch(
        &mut self,
        parts: ComparisonParts,
        target: Label,
        jt: bool,
        code: &mut CodeBuilder,
    ) -> bool {
        self.emit_non_structural_compare(
            parts,
            ComparisonConsumer::Branch {
                target,
                jump_when_true: jt,
            },
            code,
        )
    }

    fn emit_non_structural_compare(
        &mut self,
        parts: ComparisonParts,
        consumer: ComparisonConsumer,
        code: &mut CodeBuilder,
    ) -> bool {
        let ComparisonParts { op, lhs, rhs, mode } = parts;
        use IrBinOp::*;
        let lt = self.value_ty(lhs);
        // `x == null` / `x != null` / `x === null` / `x !== null` → single-operand `ifnull`/`ifnonnull`
        // (kotlinc's form), NOT `aconst_null; if_acmp*`. Computed up front so the referential-identity
        // path below doesn't claim a null comparison (a `null` literal's type is a reference).
        let lhs_null = matches!(self.ir.expr(lhs), IrExpr::Const(IrConst::Null));
        let rhs_null = matches!(self.ir.expr(rhs), IrExpr::Const(IrConst::Null));
        // Referential identity (`===`/`!==`) on two non-null references — or on a mixed reference/
        // primitive pair, whose primitive side boxes first — → `if_acmpeq`/`if_acmpne`.
        if matches!(op, RefEq | RefNe)
            && identity_compares_refs(lt, self.value_ty(rhs))
            && !lhs_null
            && !rhs_null
        {
            self.emit_identity_operands(lhs, rhs, code);
            match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    self.mark_comparison_decision(&[lhs, rhs], code);
                    if (op == RefEq) == jump_when_true {
                        code.if_acmpeq(target);
                    } else {
                        code.if_acmpne(target);
                    }
                }
                ComparisonConsumer::Discard => {
                    if !code.is_dead() {
                        code.pop();
                        code.pop();
                    }
                }
            }
            return true;
        }
        let recorded_ieee = mode == Some(krusty::ir::EqualityMode::Ieee754);
        let recorded_structural = mode == Some(krusty::ir::EqualityMode::Structural);
        if matches!(op, Eq | Ne)
            && (recorded_ieee || (mode.is_none() && self.is_ieee754_equality(lhs, rhs)))
        {
            self.emit_ieee754_equals(lhs, rhs, code);
            match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    if (op == Eq) == jump_when_true {
                        code.ifne(target);
                    } else {
                        code.ifeq(target);
                    }
                }
                ComparisonConsumer::Discard => {
                    if !code.is_dead() {
                        code.pop();
                    }
                }
            }
            return true;
        }
        let op = match op {
            RefEq => Eq,
            RefNe => Ne,
            o => o,
        };
        if matches!(op, Eq | Ne) && (lhs_null || rhs_null) {
            let operand = if lhs_null { rhs } else { lhs };
            match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    // A physical primitive arises here only for identity (`x === null`/`x !== null`): kotlinc
                    // accepts that with an always-false/true warning, whereas structural `x == null` is
                    // rejected by the front end. Use the same adapted-operand primitive as mixed identity so
                    // the `ifnull` reference slot receives a box; reference structural operands are a no-op.
                    self.emit_reference_comparison_operands(&[operand], code);
                    self.mark_comparison_decision(&[operand], code);
                    if (op == Eq) == jump_when_true {
                        code.ifnull(target);
                    } else {
                        code.ifnonnull(target);
                    }
                }
                ComparisonConsumer::Discard => {
                    if !(lhs_null && rhs_null) {
                        self.emit_reference_comparison_operands(&[operand], code);
                        if !code.is_dead() {
                            code.pop();
                        }
                    }
                }
            }
            return true;
        }
        // kotlinc's `Equals` compares by reference when either operand's type is an enum class:
        // an enum constant is a singleton and `Enum.equals` is identity.
        if matches!(op, Eq | Ne)
            && !lt.is_jvm_scalar()
            && !self.value_ty(rhs).is_jvm_scalar()
            && (self.is_enum_value(lhs) || self.is_enum_value(rhs))
        {
            self.emit_identity_operands(lhs, rhs, code);
            match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    self.mark_comparison_decision(&[lhs, rhs], code);
                    if (op == Eq) == jump_when_true {
                        code.if_acmpeq(target);
                    } else {
                        code.if_acmpne(target);
                    }
                }
                ComparisonConsumer::Discard => {
                    if !code.is_dead() {
                        code.pop();
                        code.pop();
                    }
                }
            }
            return true;
        }
        if self.is_class_value_equality(op, lhs, rhs) {
            // A class literal marks no line, so the comparison's own mark, written at its start as
            // every call's is, is the first one a later operand line would otherwise precede.
            if let Some((expression, line)) = self.comparison.own_line() {
                self.mark_expression_line(expression, line, code);
            }
            for operand in [lhs, rhs] {
                self.emitting(operand, |this| this.emit_class_value_token(operand, code));
            }
            match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    self.mark_comparison_decision(&[lhs, rhs], code);
                    if (op == Eq) == jump_when_true {
                        code.if_acmpeq(target);
                    } else {
                        code.if_acmpne(target);
                    }
                }
                ComparisonConsumer::Discard => {
                    if !code.is_dead() {
                        code.pop();
                        code.pop();
                    }
                }
            }
            return true;
        }
        if matches!(op, Eq | Ne)
            && recorded_structural
            && match consumer {
                ComparisonConsumer::Branch {
                    target,
                    jump_when_true,
                } => {
                    self.emit_primitive_to_object_branch(op, lhs, rhs, target, jump_when_true, code)
                }
                ComparisonConsumer::Discard => {
                    self.emit_primitive_to_object_discard(lhs, rhs, code)
                }
            }
        {
            return true;
        }
        // A recorded structural equality stays `Intrinsics.areEqual` even when inline substitution
        // stored both operands as scalars. Null and enum comparisons above keep their own shape.
        // Primitive equality also uses that reference form when one of its operands still occupies
        // the wrapper in an erased generic slot. This is physical JVM adaptation, not a semantic
        // reclassification: the frontend-selected mode is unchanged.
        if matches!(op, Eq | Ne)
            && (recorded_structural || self.primitive_equality_uses_erased_wrapper(mode, lhs, rhs))
        {
            return false;
        }
        // Structural equality's value result has different optimal consumers: value position can use it
        // directly, while control flow branches on it. Tell the caller to select that final operation;
        // the semantic classification itself still occurs once, here.
        if matches!(op, Eq | Ne) && !(lt.is_jvm_scalar() && self.value_ty(rhs).is_jvm_scalar()) {
            return false;
        }
        self.emit_numeric_compare(op, lhs, rhs, consumer, code);
        true
    }

    /// Kotlin's IEEE equality with a nullable floating operand: kotlinc's `Ieee754Equals` calls the
    /// `Intrinsics.areEqual` overload typed by each operand's nullability (`(Ljava/lang/Double;D)Z`,
    /// `(DLjava/lang/Double;)Z`, `(Ljava/lang/Double;Ljava/lang/Double;)Z`), marking the
    /// comparison's line before the call.
    pub(super) fn emit_nullable_ieee754_equals(
        &mut self,
        expression: ExprId,
        operand: Ty,
        args: &[ExprId],
        code: &mut CodeBuilder,
    ) {
        let &[lhs, rhs] = args else {
            panic!("IEEE equality has two operands, not {args:?}");
        };
        self.emit_operands(&[lhs, rhs], code);
        let descriptor = |ty: Ty| {
            if ty.is_jvm_scalar() {
                type_descriptor(operand)
            } else {
                type_descriptor(Ty::nullable(operand))
            }
        };
        let (left, right) = (self.value_ty(lhs), self.value_ty(rhs));
        let method = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "areEqual",
            &format!("({}{})Z", descriptor(left), descriptor(right)),
        );
        self.at_comparison_line(expression, |this| {
            this.mark_comparison_decision(&[lhs, rhs], code)
        });
        let words = [left, right]
            .iter()
            .map(|ty| if ty.is_jvm_scalar() { slot_words(*ty) } else { 1 } as i32)
            .sum::<i32>();
        code.invokestatic(method, words, 1);
    }

    /// Put the null-safe structural equality result for two references on the operand stack.
    fn emit_structural_equality(&mut self, lhs: u32, rhs: u32, code: &mut CodeBuilder) {
        // Spill if rhs is branchy (`x == when { ... }`) so lhs is not live across its merge frames.
        self.emit_reference_comparison_operands(&[lhs, rhs], code);
        self.mark_comparison_decision(&[lhs, rhs], code);
        let m = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "areEqual",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
        );
        code.invokestatic(m, 2, 1);
    }
}
