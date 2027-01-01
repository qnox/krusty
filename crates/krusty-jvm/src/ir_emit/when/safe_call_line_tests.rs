//! Line-number and `nop`-anchor placement on discarded safe-call guards whose null arm is
//! `Unit` or follows a diverging selector.

use crate::ir_emit::invariant_tests::emit_for_test;
use crate::ir_emit::EmitRun;
use krusty::ir::{
    Callee, ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrFunction, IrTypeOp, IrWhenOrigin,
};
use krusty::jvm::class_node::ClassNode;
use krusty::jvm::method_node::{Insn, Node};
use krusty::types::Ty;

const POP: u8 = 0x57;

fn build_safe_call_ir(diverging_selector: bool, explicit_unit_null: bool) -> IrFile {
    let mut ir = IrFile::default();
    let consume = ir.add_fun(IrFunction {
        name: "consume".into(),
        params: vec![Ty::String],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    let after = ir.add_fun(IrFunction {
        name: "after".into(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });

    let param_ty = if diverging_selector {
        Ty::nullable(Ty::obj("java/lang/RuntimeException"))
    } else {
        Ty::nullable(Ty::String)
    };
    let read_param = ir.add_expr(IrExpr::GetValue(0));
    let temporary_var = ir.add_expr(IrExpr::Variable {
        index: 1,
        ty: param_ty,
        init: Some(read_param),
        named: false,
    });
    let cond_read = ir.add_expr(IrExpr::GetValue(1));
    let null = ir.add_expr(IrExpr::Const(IrConst::Null));
    let condition = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, cond_read, null));
    ir.set_source_line(cond_read, 10);
    ir.set_source_line(condition, 10);

    let selector_read = ir.add_expr(IrExpr::GetValue(1));
    ir.set_source_line(selector_read, 10);
    let coerced = ir.add_expr(IrExpr::type_op(
        IrTypeOp::ImplicitCoercion,
        selector_read,
        param_ty.non_null(),
    ));
    let selector = if diverging_selector {
        let thrown = ir.add_expr(IrExpr::Throw { operand: coerced });
        ir.set_source_line(thrown, 10);
        thrown
    } else {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(consume)),
            dispatch_receiver: None,
            args: vec![coerced],
        });
        ir.set_source_line(call, 10);
        call
    };

    let null_result = if explicit_unit_null {
        ir.add_expr(IrExpr::UnitInstance)
    } else {
        let null_const = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.set_source_line(null_const, 10);
        null_const
    };
    let result_ty = if explicit_unit_null {
        Ty::Unit
    } else {
        Ty::nullable(Ty::Unit)
    };
    let guarded = ir.add_expr(IrExpr::When {
        branches: vec![(Some(condition), null_result), (None, selector)],
        origin: IrWhenOrigin::SafeCallGuard {
            guarded_local: 1,
            chain_line: 0,
            selector_exit_line: 0,
        },
    });
    ir.whens.exhaustive.insert(guarded, result_ty);
    ir.set_logical_type(guarded, result_ty);
    ir.null_guards.insert(guarded);

    let safe_call_block = ir.add_expr(IrExpr::Block {
        stmts: vec![temporary_var],
        value: Some(guarded),
    });
    ir.safe_calls.insert(safe_call_block);

    let after_call: ExprId = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(after)),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    ir.set_source_line(after_call, 11);
    let ret = ir.add_expr(IrExpr::Return(None));
    ir.set_source_line(ret, 12);
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![safe_call_block, after_call],
        value: Some(ret),
    });

    ir.add_fun(IrFunction {
        name: "box".into(),
        params: vec![param_ty],
        ret: Ty::Unit,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    ir
}

fn box_nodes(ir: &IrFile) -> Vec<Node> {
    let run = EmitRun::default();
    let classes = emit_for_test(ir, "TestKt", &run).expect("emitted class");
    assert_eq!(run.emit_error(), None);
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| name == "TestKt")
        .expect("TestKt");
    let class = ClassNode::read(bytes).expect("readable TestKt class");
    class
        .methods
        .into_iter()
        .find(|method| method.name == "box")
        .and_then(|method| method.code)
        .expect("box code")
        .nodes
}

#[test]
fn unit_safe_call_places_next_statement_line_after_folded_pop() {
    let nodes = box_nodes(&build_safe_call_ir(false, true));
    let pop_at = nodes
        .iter()
        .position(|node| *node == Node::Insn(Insn::Op(POP)))
        .expect("folded pop");
    let next_line_at = nodes
        .iter()
        .position(|node| matches!(node, Node::Line { line: 11, .. }))
        .expect("line 11");
    assert!(
        pop_at < next_line_at,
        "next statement's line must start after folded pop: {nodes:?}"
    );
}

#[test]
fn diverging_safe_call_null_path_marks_no_extra_line_and_keeps_next_line_after_pop() {
    let nodes = box_nodes(&build_safe_call_ir(true, false));
    let lines: Vec<u16> = nodes
        .iter()
        .filter_map(|node| match node {
            Node::Line { line, .. } => Some(*line),
            _ => None,
        })
        .collect();
    assert_eq!(lines, vec![10, 11, 12]);
    let pop_at = nodes
        .iter()
        .position(|node| *node == Node::Insn(Insn::Op(POP)))
        .expect("folded pop");
    let next_line_at = nodes
        .iter()
        .position(|node| matches!(node, Node::Line { line: 11, .. }))
        .expect("line 11");
    assert!(
        pop_at < next_line_at,
        "next statement's line must start after folded pop: {nodes:?}"
    );
}
