//! A generated member as a compiler plugin adds it.

use crate::ir::{IrFile, IrFunction};
use crate::types::Ty;

pub fn generated_function(ir: &mut IrFile, body: bool) -> u32 {
    let body = body.then(|| {
        ir.add_expr(crate::ir::IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        })
    });
    ir.add_fun(IrFunction {
        name: "write$Self".to_string(),
        params: vec![Ty::obj("sample/Value"), Ty::String, Ty::Unit],
        ret: Ty::Unit,
        body,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None, None, None],
    })
}
