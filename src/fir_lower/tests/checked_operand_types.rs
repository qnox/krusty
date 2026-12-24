//! Checked operand types on value nodes synthesized after FIR.

use super::*;

fn primitive_operands(ir: &IrFile, op: IrBinOp) -> Vec<(Option<Ty>, Option<Ty>)> {
    ir.exprs
        .iter()
        .filter_map(|expression| {
            let IrExpr::PrimitiveBinOp {
                op: found,
                lhs,
                rhs,
                ..
            } = expression
            else {
                return None;
            };
            (*found == op).then(|| (ir.checked_type(*lhs), ir.checked_type(*rhs)))
        })
        .collect()
}

#[test]
fn a_comparison_call_records_the_nested_compare_result() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun less(a: Comparable<Int>, b: Int): Boolean = a < b\n",
        "CheckedComparisonOperands",
    );

    assert_eq!(
        primitive_operands(&ir, IrBinOp::Lt),
        [(Some(Ty::Int), Some(Ty::Int))]
    );
}

#[test]
fn generated_data_class_equality_records_declared_field_types() {
    let ir = lower_single_source(
        "data class Count(val value: Int)\n",
        "CheckedDataClassOperands",
    );

    assert_eq!(
        primitive_operands(&ir, IrBinOp::Eq),
        [
            (Some(Ty::Int), Some(Ty::Int)),
            (Some(Ty::Boolean), Some(Ty::Boolean)),
        ]
    );
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::Equality { .. }))
            .count(),
        0,
        "generated comparisons must keep their primitive contract instead of acquiring source equality modes"
    );
}

/// Membership is realized after FIR lowering, as kotlinc's `RangeContainsLowering` runs after
/// checking: `1 <= value && value < 4` on the JVM, whose constant inclusive bound becomes exclusive.
#[test]
fn realized_range_membership_records_the_comparison_type() {
    use crate::backend::counted_loops::{
        CountedLoopPolicy, CounterLoopStyle, HeaderInlining, UntilSteps,
    };
    let ir =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            "fun contains(value: Int): Boolean = value in 1..3\n",
            "CheckedRangeMembershipOperands",
            CountedLoopPolicy {
                style: CounterLoopStyle::JavaLike,
                inlining: HeaderInlining::Kotlinc,
                until_steps: UntilSteps::Built,
            },
        );

    assert_eq!(
        primitive_operands(&ir, IrBinOp::Le),
        [(Some(Ty::Int), Some(Ty::Int))]
    );
    assert_eq!(
        primitive_operands(&ir, IrBinOp::Lt),
        [(Some(Ty::Int), Some(Ty::Int))]
    );
}

#[test]
fn a_negated_containment_call_records_its_boolean_operand() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun outside(value: Int, range: IntRange): Boolean = value !in range\n",
        "CheckedNegatedContainmentOperand",
    );
    let negations = ir.negations.iter().copied().collect::<Vec<_>>();
    assert_eq!(negations.len(), 1);
    let IrExpr::PrimitiveBinOp { lhs, rhs, .. } = ir.expr(negations[0]) else {
        panic!("a recorded negation must remain a primitive comparison");
    };

    assert_eq!(
        (ir.checked_type(*lhs), ir.checked_type(*rhs)),
        (Some(Ty::Boolean), Some(Ty::Boolean))
    );
}

/// `b - a` inside `Comparator { a, b -> b - a }` subtracts scalars. Both parameters arrive as the
/// platform box the Java method selected; each operand is coerced to `Int` before `isub`. The
/// argument keeps the platform null check, kotlinc's name-less `checkNotNull` of a local read, and
/// unboxes after it.
#[test]
fn a_comparator_lambda_unboxes_its_platform_parameters() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun test(list: MutableList<Int>) {\n\
             list.sortWith(Comparator { a, b -> b - a })\n\
         }\n",
        "ComparatorParameterUnbox",
    );
    let (lhs, rhs) = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            IrExpr::PrimitiveBinOp {
                op: IrBinOp::Sub,
                lhs,
                rhs,
                ..
            } => Some((*lhs, *rhs)),
            _ => None,
        })
        .expect("lowered comparator subtraction");
    assert_eq!(
        (unbox_chain(&ir, lhs), unbox_chain(&ir, rhs)),
        (
            UnboxChain {
                coerced_to_int: true,
                null_checked: false,
            },
            UnboxChain {
                coerced_to_int: true,
                null_checked: true,
            }
        )
    );
}

#[derive(Debug, PartialEq, Eq)]
struct UnboxChain {
    coerced_to_int: bool,
    null_checked: bool,
}

fn unbox_chain(ir: &IrFile, mut expression: u32) -> UnboxChain {
    let mut coerced_to_int = false;
    let mut null_checked = false;
    loop {
        match ir.expr(expression) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *type_operand == Ty::Int => {
                coerced_to_int = true;
                expression = *arg;
            }
            IrExpr::TypeOp { arg, .. } => expression = *arg,
            IrExpr::NotNullAssert { operand, .. } => {
                null_checked = true;
                expression = *operand;
            }
            // A parameter read is checked by name-less `checkNotNull` over the stable read, then
            // read again for its use.
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if !stmts.is_empty()
                && stmts.iter().all(|statement| {
                    matches!(ir.expr(*statement), IrExpr::NotNullAssert { .. })
                }) =>
            {
                null_checked = true;
                expression = *value;
            }
            IrExpr::GetValue(_) => {
                return UnboxChain {
                    coerced_to_int,
                    null_checked,
                };
            }
            other => panic!("operand chain ended at {other:?}"),
        }
    }
}

#[test]
fn unit_materialization_is_positionless_while_non_unit_coercion_keeps_offsets() {
    let ir = lower_single_source(
        "fun sideEffect() {}\n\
         fun nonUnit(): Int = 1\n\
         fun consume(u: Unit) {}\n\
         fun caller(flag: Boolean) {\n\
             consume(sideEffect())\n\
             if (flag) nonUnit()\n\
         }\n",
        "UnitCoercionPositionality",
    );
    let mut side_effect_units = 0usize;
    let mut non_unit_coercions = 0usize;
    for expr in &ir.exprs {
        let IrExpr::Block {
            stmts,
            value: Some(unit),
        } = expr
        else {
            continue;
        };
        let [effect] = stmts.as_slice() else {
            continue;
        };
        if !matches!(ir.expr(*unit), IrExpr::UnitInstance) {
            continue;
        }
        let IrExpr::Call { callee, .. } = ir.expr(*effect) else {
            continue;
        };
        if let Callee::Local { function: fid, .. } = &**callee {
            match ir.functions[*fid as usize].name.as_str() {
                "sideEffect" => {
                    assert_eq!(ir.source_line(*unit), None);
                    assert_eq!(ir.start_line(*unit), None);
                    side_effect_units += 1;
                }
                "nonUnit" => {
                    assert!(ir.source_line(*unit).is_some());
                    non_unit_coercions += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(side_effect_units, 1);
    assert_eq!(non_unit_coercions, 1);
}
