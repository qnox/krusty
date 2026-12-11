//! Checked range loops and membership at the common FIR-to-IR boundary.

use super::lower_single_source;
use crate::fir::FirRangeOperation;
use crate::ir::{IrCheckedOperation, IrConst, IrExpr};
use crate::types::Ty;

#[test]
fn literal_until_loop_stays_checked_until_backend_realization() {
    let ir = lower_single_source(
        "fun sum(): Int { var sum = 0; for (value in 0 until 10) sum += value; return sum }\n",
        "LiteralUntilLoop",
    );
    let loops = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::RangeLoop {
                    variable,
                    variable_name,
                    destructuring_container: false,
                    counter,
                    source:
                        crate::ir::IrProgressionSource::Literal {
                            operation,
                            start,
                            end,
                        },
                    unsigned_compare: None,
                    body,
                    label,
                    with_index: None,
                } = &**checked_op =>
            {
                Some((
                    *variable,
                    variable_name.as_deref(),
                    *counter,
                    *operation,
                    *start,
                    *end,
                    *body,
                    label.as_str(),
                ))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(loops.len(), 1);
    let (variable, name, counter, operation, start, end, body, label) = loops[0];
    assert_eq!(name, Some("value"));
    assert_eq!(counter, Ty::Int);
    assert_eq!(operation, FirRangeOperation::Until);
    assert!(matches!(ir.expr(start), IrExpr::Const(IrConst::Int(0))));
    assert!(matches!(ir.expr(end), IrExpr::Const(IrConst::Int(10))));
    assert_eq!(label, "$fir_control_0_1");
    let IrExpr::Block { stmts, value: None } = ir.expr(body) else {
        panic!("range-loop body must retain its checked statement block")
    };
    assert_eq!(stmts.len(), 1);
    assert!(matches!(ir.expr(stmts[0]), IrExpr::SetValue { .. }));
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::While { .. }))
            .count(),
        0
    );
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::Variable { index, .. } if *index == variable))
            .count(),
        0
    );
}

#[test]
fn range_loop_records_an_exact_type_stable_bound_read() {
    let ir = lower_single_source(
        "fun sum(limit: Int): Int { var sum = 0; for (value in 0 until limit) sum += value; return sum }\n",
        "StableRangeBound",
    );
    let loops = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::RangeLoop {
                    source: crate::ir::IrProgressionSource::Literal { end, .. },
                    ..
                } = &**checked_op =>
            {
                Some(*end)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(loops.len(), 1);
    let end = loops[0];
    assert!(matches!(ir.expr(end), IrExpr::GetValue(0)));
    assert_eq!(
        ir.binding_read_stability.get(&end),
        Some(&crate::ir::IrBindingStability::Stable)
    );
    assert_eq!(ir.logical_type(end), Some(Ty::Int));
}

#[test]
fn destructuring_range_loop_copies_induction_variable_into_nameless_container() {
    let source = "operator fun Int.component1() = this + 1\n\
        operator fun Int.component2() = this + 2\n\
        fun sum(): Int { var s = 0; for ((a, b) in 0..2) { s += a + b }; return s }\n";
    let ir = lower_single_source(source, "DestructuringRangeLoop");
    let destructuring_flags: Vec<_> = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::RangeLoop {
                    destructuring_container,
                    ..
                } = &**checked_op =>
            {
                Some(*destructuring_container)
            }
            _ => None,
        })
        .collect();
    assert_eq!(destructuring_flags, vec![true]);

    let realized =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            source,
            "DestructuringRangeLoop",
            crate::backend::counted_loops::CountedLoopPolicy {
                style: crate::backend::counted_loops::CounterLoopStyle::JavaLike,
                inlining: crate::backend::counted_loops::HeaderInlining::Kotlinc,
                until_steps: crate::backend::counted_loops::UntilSteps::Built,
            },
        );
    let sum_body = realized
        .functions
        .iter()
        .find(|f| f.name == "sum")
        .and_then(|f| f.body)
        .expect("sum body");
    let mut vars = Vec::new();
    let mut stack = vec![sum_body];
    while let Some(id) = stack.pop() {
        if let IrExpr::Variable {
            index,
            init: Some(init),
            named,
            ..
        } = realized.expr(id)
        {
            vars.push((*index, *named, realized.expr(*init).clone()));
        }
        crate::ir::for_each_child(&realized.exprs, id, &mut |child| stack.push(child));
    }
    // The loop induction variable is an unnamed temporary (`Const(0)`) and the destructuring
    // container is a second unnamed temporary initialized from `GetValue(induction)`.
    let container = vars
        .iter()
        .find(|(_, named, init)| !named && matches!(init, IrExpr::GetValue(_)))
        .expect("nameless destructuring container copied from induction variable");
    assert!(vars.iter().any(|(slot, named, init)| {
        !named
            && !matches!(init, IrExpr::GetValue(src) if *src == *slot)
            && matches!(container.2, IrExpr::GetValue(ind) if ind == *slot)
    }));
}
