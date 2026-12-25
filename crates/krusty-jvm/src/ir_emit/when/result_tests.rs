//! The JVM emitter types a value `when` by the result its producer recorded, never by its
//! branches.

use crate::ir_emit::invariant_tests::emit_for_test;
use crate::ir_emit::EmitRun;
use krusty::ir::{IrConst, IrExpr, IrFile, IrFunction};
use krusty::types::Ty;

/// `fun box(c: Boolean): Any = if (c) "a" else 1`, with the `when`'s result recorded as `result`
/// when there is one.
fn conditional_function(result: Option<Ty>) -> IrFile {
    let mut ir = IrFile::default();
    let condition = ir.add_expr(IrExpr::GetValue(0));
    let text = ir.add_expr(IrExpr::Const(IrConst::String("a".into())));
    let number = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
    let boxed = ir.add_expr(IrExpr::type_op(
        krusty::ir::IrTypeOp::ImplicitCoercion,
        number,
        Ty::obj("kotlin/Any"),
    ));
    let branches = vec![(Some(condition), text), (None, boxed)];
    let when = match result {
        Some(result) => ir.add_when(branches, result),
        None => ir.add_expr(IrExpr::When {
            branches,
            origin: krusty::ir::IrWhenOrigin::Synthesized,
        }),
    };
    let returned = ir.add_expr(IrExpr::Return(Some(when)));
    ir.add_fun(IrFunction {
        name: "box".into(),
        params: vec![Ty::Boolean],
        ret: Ty::obj("kotlin/Any"),
        body: Some(returned),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    ir
}

#[test]
fn a_value_when_is_emitted_at_its_recorded_result() {
    let run = EmitRun::default();
    let classes = emit_for_test(
        &conditional_function(Some(Ty::obj("kotlin/Any"))),
        "TestKt",
        &run,
    )
    .expect("emitted class");
    assert_eq!(run.emit_error(), None);
    assert!(classes.iter().any(|(name, _)| name == "TestKt"));
}

#[test]
fn a_value_when_without_a_recorded_result_is_rejected() {
    let run = EmitRun::default();
    assert!(
        emit_for_test(&conditional_function(None), "TestKt", &run).is_none(),
        "emission must not join the branches of an unrecorded `when`"
    );
    assert_eq!(
        run.emit_error().as_deref(),
        Some("a value `when` has no recorded result type"),
    );
}

#[test]
fn an_erased_when_arm_reads_a_shared_reference_cell_without_a_checkcast() {
    let mut ir = IrFile::default();
    let condition = ir.add_expr(IrExpr::GetValue(0));
    let holder = ir.add_expr(IrExpr::GetValue(1));
    let cell_read = ir.add_expr(IrExpr::RefGet {
        holder,
        elem: Ty::nullable(Ty::String),
    });
    let fallback = ir.add_expr(IrExpr::GetValue(2));
    let when = ir.add_when(
        vec![(Some(condition), cell_read), (None, fallback)],
        Ty::nullable(Ty::obj("kotlin/Any")),
    );
    let returned = ir.add_expr(IrExpr::Return(Some(when)));
    ir.add_fun(IrFunction {
        name: "box".into(),
        params: vec![
            Ty::Boolean,
            Ty::obj("kotlin/jvm/internal/Ref$ObjectRef"),
            Ty::nullable(Ty::obj("kotlin/Any")),
        ],
        ret: Ty::nullable(Ty::obj("kotlin/Any")),
        body: Some(returned),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None, None, None],
    });
    let run = EmitRun::default();
    let classes = emit_for_test(&ir, "TestKt", &run).expect("emitted class");
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| name == "TestKt")
        .expect("facade class");
    let method = krusty::jvm::classreader::read_method_code(
        bytes,
        "box",
        "(ZLkotlin/jvm/internal/Ref$ObjectRef;Ljava/lang/Object;)Ljava/lang/Object;",
    )
    .expect("box code");
    // opcode 0xc0 = checkcast
    assert!(
        !method.code.contains(&0xc0),
        "erased Any? join arm must not narrow Ref$ObjectRef.element to String"
    );
}

#[test]
fn chained_else_if_emits_int_switch_while_block_else_and_mixed_subjects_do_not() {
    use krusty::ir::{IrBinOp, IrWhenOrigin};
    use krusty::jvm::classreader::read_method_code;

    let build_if = |ir: &mut IrFile, second_subject: u32, wrap_else_in_block: bool| -> u32 {
        let one = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let two = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let read_first = ir.add_expr(IrExpr::GetValue(0));
        let cond_one = ir.add_expr(IrExpr::PrimitiveBinOp {
            op: IrBinOp::Eq,
            lhs: read_first,
            rhs: one,
            zero_divisor: None,
            source_operator: true,
        });
        let read_second = ir.add_expr(IrExpr::GetValue(second_subject));
        let cond_two = ir.add_expr(IrExpr::PrimitiveBinOp {
            op: IrBinOp::Eq,
            lhs: read_second,
            rhs: two,
            zero_divisor: None,
            source_operator: true,
        });
        let ten = ir.add_expr(IrExpr::Const(IrConst::Int(10)));
        let twenty = ir.add_expr(IrExpr::Const(IrConst::Int(20)));
        let thirty = ir.add_expr(IrExpr::Const(IrConst::Int(30)));
        let inner = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond_two), twenty), (None, thirty)],
            origin: IrWhenOrigin::If,
        });
        ir.whens.exhaustive.insert(inner, Ty::Int);
        let else_arm = if wrap_else_in_block {
            ir.add_expr(IrExpr::Block {
                stmts: Vec::new(),
                value: Some(inner),
            })
        } else {
            inner
        };
        let outer = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond_one), ten), (None, else_arm)],
            origin: IrWhenOrigin::If,
        });
        ir.whens.exhaustive.insert(outer, Ty::Int);
        outer
    };

    let mut ir = IrFile::default();
    let chained = build_if(&mut ir, 0, false);
    let chained_ret = ir.add_expr(IrExpr::Return(Some(chained)));
    ir.add_fun(IrFunction {
        name: "chained".into(),
        params: vec![Ty::Int, Ty::Int],
        ret: Ty::Int,
        body: Some(chained_ret),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None, None],
    });

    let blocked = build_if(&mut ir, 0, true);
    let blocked_ret = ir.add_expr(IrExpr::Return(Some(blocked)));
    ir.add_fun(IrFunction {
        name: "blocked".into(),
        params: vec![Ty::Int, Ty::Int],
        ret: Ty::Int,
        body: Some(blocked_ret),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None, None],
    });

    let mixed = build_if(&mut ir, 1, false);
    let mixed_ret = ir.add_expr(IrExpr::Return(Some(mixed)));
    ir.add_fun(IrFunction {
        name: "mixed".into(),
        params: vec![Ty::Int, Ty::Int],
        ret: Ty::Int,
        body: Some(mixed_ret),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None, None],
    });

    let run = EmitRun::default();
    let classes = emit_for_test(&ir, "SwitchTestKt", &run).expect("emitted class");
    assert_eq!(run.emit_error(), None);
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| name == "SwitchTestKt")
        .expect("facade class");

    let code_of = |name: &str| read_method_code(bytes, name, "(II)I").expect("method code");
    assert!(code_of("chained").code.contains(&0xaa));
    assert!(!code_of("blocked").code.contains(&0xaa));
    assert!(!code_of("blocked").code.contains(&0xab));
    assert!(!code_of("mixed").code.contains(&0xaa));
    assert!(!code_of("mixed").code.contains(&0xab));
}

#[test]
fn exhaustive_unit_switch_in_value_position_materializes_unit_per_arm_and_empty_when_skips_line() {
    use krusty::ir::{IrBinOp, IrWhenOrigin};
    use krusty::jvm::classreader::read_method_code;

    let mut ir = IrFile::default();
    let cond = |ir: &mut IrFile, key: i32| {
        let subject = ir.add_expr(IrExpr::GetValue(0));
        let constant = ir.add_expr(IrExpr::Const(IrConst::Int(key)));
        ir.add_expr(IrExpr::PrimitiveBinOp {
            op: IrBinOp::Eq,
            lhs: subject,
            rhs: constant,
            zero_divisor: None,
            source_operator: true,
        })
    };
    let arm_one = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    });
    let arm_two = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    });
    let branches = vec![
        (Some(cond(&mut ir, 1)), arm_one),
        (Some(cond(&mut ir, 2)), arm_two),
    ];
    let unit_switch = ir.add_when(branches, Ty::Unit);
    ir.whens.exhaustive.insert(unit_switch, Ty::Unit);
    let unit_instance = ir.add_expr(IrExpr::UnitInstance);
    let unit_index = unit_instance as usize;
    ir.settle_positions(
        unit_index..unit_index + 1,
        krusty::ir::IrNodePosition::default(),
    );
    let coerced_unit_switch = ir.add_expr(IrExpr::Block {
        stmts: vec![unit_switch],
        value: Some(unit_instance),
    });
    ir.whens.unit_value_wrappers.insert(coerced_unit_switch);
    let unit_local = ir.add_expr(IrExpr::Variable {
        index: 1,
        init: Some(coerced_unit_switch),
        ty: Ty::Unit,
        named: true,
    });
    let ok = ir.add_expr(IrExpr::GetValue(1));
    let unit_ret = ir.add_expr(IrExpr::Return(Some(ok)));
    let unit_body = ir.add_expr(IrExpr::Block {
        stmts: vec![unit_local, unit_ret],
        value: None,
    });
    ir.add_fun(IrFunction {
        name: "unitSwitch".into(),
        params: vec![Ty::Int],
        ret: Ty::obj("kotlin/Unit"),
        body: Some(unit_body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });

    let empty_when = ir.add_expr(IrExpr::When {
        branches: Vec::new(),
        origin: IrWhenOrigin::When,
    });
    ir.whens.source_lines.insert(empty_when, 4);
    ir.set_source_line(empty_when, 4);
    let ret_void = ir.add_expr(IrExpr::Return(None));
    ir.set_source_line(ret_void, 5);
    let empty_body = ir.add_expr(IrExpr::Block {
        stmts: vec![empty_when, ret_void],
        value: None,
    });
    ir.add_fun(IrFunction {
        name: "emptyWhen".into(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: Some(empty_body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });

    let run = EmitRun::default();
    let classes = emit_for_test(&ir, "UnitWhenKt", &run).expect("emitted class");
    assert_eq!(run.emit_error(), None);
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| name == "UnitWhenKt")
        .expect("facade class");

    let unit_code =
        read_method_code(bytes, "unitSwitch", "(I)Lkotlin/Unit;").expect("unitSwitch code");
    assert!(
        unit_code.code.contains(&0xaa),
        "expected switch in unitSwitch"
    );
    assert_eq!(
        unit_code.code.iter().filter(|&&op| op == 0xb2).count(),
        2,
        "each arm of an exhaustive Unit switch materializes Unit.INSTANCE itself"
    );

    let empty_code = read_method_code(bytes, "emptyWhen", "()V").expect("emptyWhen code");
    assert!(
        !empty_code.lines.iter().any(|&(_, line)| line == 4),
        "branchless `when {{}}` must not emit a LineNumberTable entry: {:?}",
        empty_code.lines
    );
}
