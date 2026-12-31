//! JVM emission of a primitive numeric comparison: its operands and its final branch.
//!
//! Checked IR carries a mixed-width comparison's operands already promoted to the compared type,
//! each narrower one through an `ImplicitCoercion`. How that widening is realized is this
//! backend's choice. kotlinc widens a constant operand at compile time, so `d < 1.0F` compares
//! against `dconst_1` and `a == 3` on a `Long` against `ldc2_w 3`, while arithmetic (`d + 1.0F`)
//! keeps its runtime `fconst_1; f2d`. Only the comparison path here pushes a widened constant.

use super::*;

impl Emitter<'_> {
    /// Emit numeric comparison operands and either branch or discard the compared operands.
    pub(super) fn emit_numeric_compare(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
        consumer: super::comparison_branches::ComparisonConsumer,
        code: &mut CodeBuilder,
    ) {
        use super::comparison_branches::ComparisonConsumer;
        use IrBinOp::*;
        // `compare(a, b) <op> 0` IS `a <op> b`. Kotlin's `<`/`<=`/`>`/`>=` are the `compareTo`
        // operator, so the front end models them as a three-way comparison tested against zero —
        // but that result exists only to be tested, and kotlinc emits the direct comparison
        // (`if_icmpge`, or `lcmp` + `ifge`). Unwrapping HERE keeps the operand rules below (the
        // zero-literal form, the int category) as the single place comparisons are shaped.
        if let Some((left, right, direct)) = self.primitive_compare_operands(op, lhs, rhs) {
            self.emit_numeric_compare(direct, left, right, consumer, code);
            return;
        }
        let lt = self.value_ty(lhs);
        let rt = self.value_ty(rhs);
        if !lt.is_jvm_scalar() || !rt.is_jvm_scalar() {
            krusty::trace_compiler!(
                "emit",
                "non-scalar numeric comparison lhs={lhs} {:?} ty={lt:?}, rhs={rhs} {:?} ty={rt:?}",
                self.ir.expr(lhs),
                self.ir.expr(rhs),
            );
        }
        // Signed equality against `0` uses the single-operand compare-to-zero branch (`ifeq`/`ifne`)
        // on either side. Unsigned equality only elides a right-side `0u`; kotlinc keeps
        // `iconst_0; ...; if_icmpne` when `0u` is on the left. Orderings keep both operands.
        let int_cat = numeric_cmp_int_category(lt, rt);
        let zero = |e: u32, is_lhs: bool| {
            let constant = self.compared_constant(e).or_else(|| match self.ir.expr(e) {
                IrExpr::Const(constant) => Some(constant.clone()),
                _ => None,
            });
            constant
                .as_ref()
                .is_some_and(|c| drops_zero_operand(c, op, is_lhs))
        };
        let cmp0_int = if int_cat && zero(rhs, false) {
            self.emit_value(lhs, code);
            Some((op, lt))
        } else if int_cat && zero(lhs, true) {
            self.emit_value(rhs, code);
            Some((op, rt))
        } else {
            self.emit_comparison_operands(lhs, rhs, code);
            None
        };
        let ComparisonConsumer::Branch {
            target,
            jump_when_true: jt,
        } = consumer
        else {
            if !code.is_dead() {
                if let Some((_, kept)) = cmp0_int {
                    super::discard(kept, code);
                } else {
                    super::discard(rt, code);
                    super::discard(lt, code);
                }
            }
            return;
        };
        // An operand that carried its OWN source line leaves that line in effect. The comparison
        // marks its own line at the jump, after a wide operand's three-way `*cmp`
        // (`mark_comparison_decision`); one without a line of its own belongs to the statement
        // around it, so the instruction that compares returns to the statement's line.
        let own_line = self.comparison.own_line().is_some();
        if !int_cat {
            if !own_line {
                self.return_to_statement_line(&[lhs, rhs], code);
            } else if op == Ne || self.comparison.is_short_circuit_operand {
                // kotlinc's `a != b` is `not(a == b)`: the negation marks its line before the
                // equality decides (`Not.BooleanNegation`), which is before the `*cmp`. So does a
                // `&&`/`||`, once an operand of it is computed.
                self.mark_comparison_decision(&[lhs, rhs], code);
            }
            // `>`/`>=` use the `*l` float-compare variant, `<`/`<=` the `*g` — so NaN yields false
            // (kotlinc). Long has no NaN distinction but shares the three-way-result branch below.
            let nan_l = matches!(op, Gt | Ge);
            match lt {
                Ty::Long | Ty::ULong => code.lcmp(),
                Ty::Double => {
                    if nan_l {
                        code.dcmpl()
                    } else {
                        code.dcmpg()
                    }
                }
                Ty::Float => {
                    if nan_l {
                        code.fcmpl()
                    } else {
                        code.fcmpg()
                    }
                }
                _ => unreachable!("int_cat is false only for Long/ULong/Double/Float"),
            }
        }
        self.mark_comparison_decision(&[lhs, rhs], code);
        match cmp0_int {
            Some((o, _)) => cmp0_branch(o, jt, target, code),
            None if !int_cat => cmp0_branch(op, jt, target, code),
            None => icmp_branch(op, jt, target, code),
        }
    }

    /// Push a numeric comparison's operands, each constant one already at the compared width.
    ///
    /// A later operand that cannot carry the operand stack is evaluated into temporaries first, as
    /// every operand sequence is; those temporaries hold the operands exactly as checked IR computes
    /// them.
    pub(super) fn emit_comparison_operands(&mut self, lhs: u32, rhs: u32, code: &mut CodeBuilder) {
        if self.spills_operand_prefix(rhs) {
            self.emit_operands(&[lhs, rhs], code);
            return;
        }
        for operand in [lhs, rhs] {
            match self.compared_constant(operand) {
                Some(IrConst::Long(value)) => code.push_long(value, self.cw),
                Some(IrConst::Float(value)) => code.push_float(value, self.cw),
                Some(IrConst::Double(value)) => code.push_double(value, self.cw),
                _ => self.emit_value(operand, code),
            }
        }
    }

    /// `operand` as a constant of its compared width, when it is a numeric constant that checked IR
    /// widens to a wider primitive.
    fn compared_constant(&self, operand: u32) -> Option<IrConst> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(operand)
        else {
            return None;
        };
        let IrExpr::Const(constant) = self.ir.expr(*arg) else {
            return None;
        };
        Some(match (constant, type_operand.canonical_semantic()) {
            (IrConst::Byte(value), Ty::Int) => IrConst::Int(i32::from(*value)),
            (IrConst::Short(value), Ty::Int) => IrConst::Int(i32::from(*value)),
            (IrConst::Int(value), Ty::Long) => IrConst::Long(i64::from(*value)),
            (IrConst::Int(value), Ty::Float) => IrConst::Float(*value as f32),
            (IrConst::Int(value), Ty::Double) => IrConst::Double(f64::from(*value)),
            (IrConst::Long(value), Ty::Float) => IrConst::Float(*value as f32),
            (IrConst::Long(value), Ty::Double) => IrConst::Double(*value as f64),
            (IrConst::Float(value), Ty::Double) => IrConst::Double(f64::from(*value)),
            _ => return None,
        })
    }

    /// The two operands of a `compare(a, b) <op> 0`, with the comparison to apply to them directly.
    fn primitive_compare_operands(
        &self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
    ) -> Option<(u32, u32, IrBinOp)> {
        krusty::ir::direct_primitive_compare(self.ir, |expr| self.value_ty(expr), op, lhs, rhs)
            .map(|direct| (direct.receiver, direct.argument, direct.op))
    }
}

fn drops_zero_operand(constant: &IrConst, op: IrBinOp, is_lhs: bool) -> bool {
    if !matches!(op, IrBinOp::Eq | IrBinOp::Ne) {
        return false;
    }
    match constant {
        IrConst::Int(0) | IrConst::Byte(0) | IrConst::Short(0) => true,
        IrConst::UByte(0) | IrConst::UShort(0) | IrConst::UInt(0) => !is_lhs,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_zero_only_drops_on_rhs_of_equality() {
        for zero in [IrConst::UByte(0), IrConst::UShort(0), IrConst::UInt(0)] {
            assert!(drops_zero_operand(&zero, IrBinOp::Eq, false));
            assert!(drops_zero_operand(&zero, IrBinOp::Ne, false));
            assert!(!drops_zero_operand(&zero, IrBinOp::Eq, true));
            assert!(!drops_zero_operand(&zero, IrBinOp::Ne, true));
            assert!(!drops_zero_operand(&zero, IrBinOp::Lt, false));
        }
        for zero in [IrConst::Byte(0), IrConst::Short(0), IrConst::Int(0)] {
            assert!(drops_zero_operand(&zero, IrBinOp::Eq, false));
            assert!(drops_zero_operand(&zero, IrBinOp::Eq, true));
            assert!(drops_zero_operand(&zero, IrBinOp::Ne, true));
            assert!(!drops_zero_operand(&zero, IrBinOp::Lt, false));
        }
    }
}
