//! `serializer(vararg typeParamsSerializers)`, the member of `SerializerFactory` the frontend
//! declares beside a serializable class's `serializer()` where the run-time lookup of a serializer
//! calls it, as kotlinc declares it there. It passes each element to the typed `serializer()`.

use super::{
    complete_generated_body, frontend_declaration, frontend_serializer_accessor,
    generated_body_placeholder, serializer_accessor_owner, KSERIALIZER_FQ,
};
use crate::ir::{ClassId, IrExpr, IrFile};
use crate::libraries::PluginExpressionDeclaration;
use crate::types::{Ty, TypeName};

pub(super) const SERIALIZER_FACTORY: &str = "kotlinx/serialization/internal/SerializerFactory";

pub(super) const FACTORY: PluginExpressionDeclaration = PluginExpressionDeclaration {
    plugin: "serialization",
    operation: "serializerFactory",
};

/// Give the factory member of `class_id`'s owner, when it has one, its placeholder body.
pub(super) fn declare(ir: &mut IrFile, class_id: ClassId) {
    let Some((owner, function)) = member(ir, class_id) else {
        return;
    };
    let body = generated_body_placeholder(ir, owner);
    assert!(
        ir.functions[function as usize].body.replace(body).is_none(),
        "a frontend plugin declaration is declared once"
    );
}

/// Realize the factory member [`declare`] gave a placeholder body.
pub(super) fn complete(ir: &mut IrFile, class_id: ClassId) {
    let Some((owner, function)) = member(ir, class_id) else {
        return;
    };
    let owner_id = ir
        .class_id_by_name(owner)
        .expect("a serializer() owner is a class of this file");
    let accessor = frontend_serializer_accessor(ir, owner)
        .expect("a serializable class's owner declares serializer()");
    let accessor_index = ir.classes[owner_id as usize]
        .methods
        .iter()
        .position(|&method| method == accessor)
        .expect("serializer() is a member of its owner") as u32;
    let arity = ir.functions[accessor as usize].params.len();
    let serializer = Ty::obj_args(
        KSERIALIZER_FQ,
        &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
    );
    let arguments = (0..arity)
        .map(|position| {
            let values = ir.add_expr(IrExpr::GetValue(1));
            let index = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(position as i32)));
            let element = ir.add_expr(IrExpr::Call {
                callee: Box::new(crate::ir::Callee::Intrinsic {
                    operation: crate::ir::IrIntrinsic::array_get(),
                    ret: serializer,
                }),
                dispatch_receiver: Some(values),
                args: vec![index],
            });
            ir.set_logical_type(element, serializer);
            Some(element)
        })
        .collect();
    let this = ir.add_expr(IrExpr::GetValue(0));
    let typed = ir.add_expr(IrExpr::MethodCall {
        class: owner_id,
        index: accessor_index,
        receiver: this,
        args: arguments,
        type_arguments: Box::default(),
    });
    ir.set_logical_type(typed, serializer);
    let returned = ir.add_expr(IrExpr::Return(Some(typed)));
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    });
    complete_generated_body(ir, function, body);
}

fn member(ir: &IrFile, class_id: ClassId) -> Option<(TypeName, u32)> {
    let class = &ir.classes[class_id as usize];
    if !class.is_object && class.companion_class.is_none() {
        return None;
    }
    let owner = serializer_accessor_owner(ir, class_id);
    frontend_declaration(ir, owner, &FACTORY).map(|function| (owner, function))
}
