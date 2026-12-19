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
                    variable_ty,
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
                assert_eq!(*variable_ty, *counter);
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

#[test]
fn stepped_and_reversed_loop_realization_matches_kotlinc_header_rules() {
    let source = "fun two() = 2\n\
        fun bad(): Int { var s = 0; for (i in 1..7 step -1) { s += i }; return s }\n\
        fun callStep(): Int { var s = 0; for (i in 1..8 step two()) { s += i }; return s }\n\
        fun valStep(k: Int): Int { var s = 0; for (i in 1..8 step k) { s += i }; return s }\n\
        fun revDownStep(): Int { var s = 0; for (i in (8 downTo 1 step 2).reversed()) { s += i }; return s }\n\
        fun revRevUpStep(): Int { var s = 0; for (i in (1..8 step 2).reversed().reversed()) { s += i }; return s }\n";
    let realized =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            source,
            "SteppedHeaders",
            crate::backend::counted_loops::CountedLoopPolicy {
                style: crate::backend::counted_loops::CounterLoopStyle::JavaLike,
                inlining: crate::backend::counted_loops::HeaderInlining::Kotlinc,
                until_steps: crate::backend::counted_loops::UntilSteps::Built,
            },
        );
    let body_of = |name: &str| {
        realized
            .functions
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.body)
            .expect("function body")
    };
    let collect = |root: crate::ir::ExprId| -> Vec<&IrExpr> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            out.push(realized.expr(id));
            crate::ir::for_each_child(&realized.exprs, id, &mut |child| stack.push(child));
        }
        out
    };
    // Constant illegal step folds its message string.
    assert!(collect(body_of("bad")).iter().any(|expr| matches!(
        expr,
        IrExpr::Const(IrConst::String(s)) if s.as_str() == Some("Step must be positive, was: -1.")
    )));
    // Non-constant `step two()` copies into a temporary step local; `step k` uses `k` directly.
    let call_step_vars = collect(body_of("callStep"))
        .into_iter()
        .filter(|expr| matches!(expr, IrExpr::Variable { named: false, .. }))
        .count();
    let val_step_vars = collect(body_of("valStep"))
        .into_iter()
        .filter(|expr| matches!(expr, IrExpr::Variable { named: false, .. }))
        .count();
    assert!(call_step_vars > val_step_vars);
    // `(8 downTo 1 step 2).reversed()` emits a runtime `PrimitiveNeg`; `(1..8 step 2).reversed().reversed()` folds.
    assert!(collect(body_of("revDownStep"))
        .iter()
        .any(|expr| matches!(expr, IrExpr::PrimitiveNeg { ty: Ty::Int, .. })));
    assert!(!collect(body_of("revRevUpStep"))
        .iter()
        .any(|expr| matches!(expr, IrExpr::PrimitiveNeg { .. })));
}

#[test]
fn ubyte_and_ushort_ranges_lower_to_uint_counted_loops() {
    assert_eq!(
        Ty::range_counter_type_for(Ty::UByte, Ty::UByte),
        Some(Ty::UInt)
    );
    assert_eq!(
        Ty::range_counter_type_for(Ty::UShort, Ty::UShort),
        Some(Ty::UInt)
    );
    assert_eq!(Ty::range_counter_type_for(Ty::UByte, Ty::UShort), None);
    let source = include_str!("../../../tests/box_regressions/narrowUnsignedCountedLoops.kt");
    let realized =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            source,
            "UByteUShortLoops",
            crate::backend::counted_loops::CountedLoopPolicy {
                style: crate::backend::counted_loops::CounterLoopStyle::JavaLike,
                inlining: crate::backend::counted_loops::HeaderInlining::Kotlinc,
                until_steps: crate::backend::counted_loops::UntilSteps::Built,
            },
        );
    // All five loops are realized as counted loops (`While`) rather than iterator loops.
    let while_count = realized
        .exprs
        .iter()
        .filter(|expr| matches!(expr, IrExpr::While { .. }))
        .count();
    assert_eq!(while_count, 5);
    // Constant `5u.toUByte() downTo 10u.toUByte()` folds its bounds to `UInt` constants.
    let const_body = realized
        .functions
        .iter()
        .find(|f| f.name == "constBytes")
        .and_then(|f| f.body)
        .expect("constBytes body");
    let mut stack = vec![const_body];
    let mut uint_consts = Vec::new();
    while let Some(id) = stack.pop() {
        if let IrExpr::Const(IrConst::UInt(v)) = realized.expr(id) {
            uint_consts.push(*v);
        }
        crate::ir::for_each_child(&realized.exprs, id, &mut |child| stack.push(child));
    }
    assert!(uint_consts.contains(&5));
    assert!(uint_consts.contains(&10));
}

#[test]
fn narrow_extreme_constant_bounds_keep_inclusive_loops() {
    let source = "const val MB = Byte.MIN_VALUE\n\
        const val MB_MAX = Byte.MAX_VALUE\n\
        fun byteUp(): Int { var s = 0; for (i in MB..MB_MAX) { s += i }; return s }\n\
        fun byteDown(): Int { var s = 0; for (i in (MB + 1) downTo MB) { s += i }; return s }\n";
    let realized =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            source,
            "NarrowExtremeBounds",
            crate::backend::counted_loops::CountedLoopPolicy {
                style: crate::backend::counted_loops::CounterLoopStyle::JavaLike,
                inlining: crate::backend::counted_loops::HeaderInlining::Kotlinc,
                until_steps: crate::backend::counted_loops::UntilSteps::Built,
            },
        );
    let has_const = |name: &str, expected: i32| {
        let root = realized
            .functions
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.body)
            .expect("function body");
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if matches!(realized.expr(id), IrExpr::Const(IrConst::Int(v)) if *v == expected) {
                return true;
            }
            crate::ir::for_each_child(&realized.exprs, id, &mut |child| stack.push(child));
        }
        false
    };
    assert!(has_const("byteUp", 127));
    assert!(!has_const("byteUp", 128));
    assert!(has_const("byteDown", -128));
    assert!(!has_const("byteDown", -129));
}

#[test]
fn stepped_narrow_bounds_keep_operand_type_in_header_temporaries() {
    let source = "val maxUb = UByte.MAX_VALUE\n\
        fun ubyteStepped(): UInt {\n\
            var s = 0u\n\
            for (i in (maxUb - 5u).toUByte()..maxUb step 3) { s += i }\n\
            return s\n\
        }\n\
        fun mixedIntLong(a: Int, b: Long): Long {\n\
            var s = 0L\n\
            for (i in (a + 1)..b step 3L) { s += i }\n\
            return s\n\
        }\n";
    let realized =
        crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_with_jvm_stdlib(
            source,
            "SteppedNarrowTemporaries",
            crate::backend::counted_loops::CountedLoopPolicy {
                style: crate::backend::counted_loops::CounterLoopStyle::JavaLike,
                inlining: crate::backend::counted_loops::HeaderInlining::Kotlinc,
                until_steps: crate::backend::counted_loops::UntilSteps::Built,
            },
        );
    let temporary_types = |name: &str| -> Vec<Ty> {
        let root = realized
            .functions
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.body)
            .expect("function body");
        let mut stack = vec![root];
        let mut types = Vec::new();
        while let Some(id) = stack.pop() {
            if let IrExpr::Variable {
                named: false, ty, ..
            } = realized.expr(id)
            {
                types.push(*ty);
            }
            crate::ir::for_each_child(&realized.exprs, id, &mut |child| stack.push(child));
        }
        types
    };
    let ubyte_temps = temporary_types("ubyteStepped");
    assert_eq!(ubyte_temps.iter().filter(|&&ty| ty == Ty::UByte).count(), 2);
    assert!(ubyte_temps.contains(&Ty::UInt));
    let mixed_temps = temporary_types("mixedIntLong");
    assert_eq!(mixed_temps.iter().filter(|&&ty| ty == Ty::Int).count(), 1);
}

#[test]
fn explicit_nullable_loop_variable_preserves_variable_ty_on_range_loop() {
    let ir = lower_single_source(
        "fun sum(): Int { var s = 0; for (i: Int? in 1..3) { if (i != null) s += i }; return s }\n",
        "ExplicitNullableLoopVariable",
    );
    let types = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::RangeLoop {
                    variable_ty,
                    counter,
                    ..
                } = &**checked_op =>
            {
                Some((*variable_ty, *counter))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(types, vec![(Ty::nullable(Ty::Int), Ty::Int)]);
}
