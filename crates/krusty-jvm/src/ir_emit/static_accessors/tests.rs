use super::body_exports_private_access;
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, FnParamInfo, IrConst, IrExpr, IrFile, IrFunction};
use krusty::types::Ty;

fn function(ir: &mut IrFile, name: &str, body: ExprId, default: ExprId) -> u32 {
    let id = ir.add_fun(IrFunction {
        name: name.to_owned(),
        params: vec![Ty::Int],
        ret: Ty::Int,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.facts_mut(id).params = Some(FnParamInfo::source_defaults(
        vec!["value".to_owned()],
        vec![Some(default)],
    ));
    id
}

#[test]
fn private_access_exports_cover_only_the_selected_function_roots() {
    let mut ir = IrFile::default();
    let local_body = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
    let local_default = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
    let exported_body = ir.add_expr(IrExpr::Const(IrConst::Int(3)));
    let exported_default = ir.add_expr(IrExpr::Const(IrConst::Int(4)));
    function(&mut ir, "local", local_body, local_default);
    let exported = function(&mut ir, "exported", exported_body, exported_default);
    let exporting = HashSet::from_iter([exported]);

    for root in [exported_body, exported_default] {
        assert!(body_exports_private_access(&ir, &exporting, root));
    }
    for root in [local_body, local_default] {
        assert!(!body_exports_private_access(&ir, &exporting, root));
    }
    assert!(!body_exports_private_access(
        &ir,
        &HashSet::default(),
        exported_body
    ));
}
