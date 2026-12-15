//! A reference a producer typed as the plain function type is the declaration reference of its
//! forwarding wrapper, as one typed as the reflective function type is.

use super::demo_package::{demo, Body, T};
use super::{base, local_symbol, public_symbol, validated};
use crate::ir::IrExpr;
use crate::klib_lowering::callable_references::declaration_reference;
use crate::klib_lowering::DependencyBodyUnit;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrBody, KlibIrExprId, KlibIrExprKind, KlibIrFunction, KlibIrParameter, KlibIrStatement,
    KlibIrType, KlibIrTypeArgument, KlibIrVariance,
};
use crate::metadata::klib_ir::KlibIrSymbolKind;
use crate::types::Ty;

/// A rich reference to the `demo` function `g(Int): Int`, typed as the class `family` of one
/// parameter, whose wrapper forwards its parameter.
fn reference_to_g(body: &mut Body, family: &str, invoke_owner: &str) -> KlibIrExprId {
    let int = body.ty(T::Int);
    let symbol = local_symbol(KlibIrSymbolKind::Function, 91000);
    let parameter = KlibIrParameter {
        base: base(local_symbol(KlibIrSymbolKind::ValueParameter, 91001)),
        name: "p0".to_owned(),
        ty: int,
        vararg_element_type: None,
        default_value: None,
    };
    let forwarded = body.get(&parameter.base.symbol, T::Int);
    let target = body.signatures["g"].clone();
    let call = body.call_signature(target.clone(), vec![forwarded], None, T::Int);
    let returned = body.expr(
        T::Nothing,
        KlibIrExprKind::Return {
            target: symbol.clone(),
            value: call,
        },
    );
    let function = body.arena.push_function(KlibIrFunction {
        base: base(symbol),
        name: "g".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: vec![parameter],
        return_type: int,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(
            returned,
        )])),
    });
    let mut function_type = T::Any.klib();
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = &mut function_type
    else {
        unreachable!()
    };
    *classifier = public_symbol(
        KlibIrSymbolKind::Class,
        KlibPublicIdSignature::classifier(crate::types::type_name(family)),
    );
    *arguments = vec![
        KlibIrTypeArgument::Type {
            variance: KlibIrVariance::Invariant,
            ty: int
        };
        2
    ];
    let ty = body.arena.push_type(function_type);
    let invoke = KlibPublicIdSignature::classifier(crate::types::type_name(invoke_owner))
        .member_function("invoke", "invoke(1:0){}");
    body.arena.push_expr(
        Some(ty),
        KlibIrExprKind::RichFunctionReference {
            bound_values: Vec::new(),
            reflection_target: Some(public_symbol(KlibIrSymbolKind::Function, target)),
            overridden: public_symbol(KlibIrSymbolKind::Function, invoke),
            invoke: function,
            flags: 0,
            origin: None,
        },
    )
}

#[test]
fn a_reference_of_the_plain_function_type_is_a_declaration_reference_as_the_reflective_one_is() {
    for (family, invoke_owner) in [
        ("kotlin/reflect/KFunction1", "kotlin/reflect/KFunction1"),
        ("kotlin/Function1", "kotlin/Function1"),
    ] {
        let _ = demo(&[("g", &[T::Int], T::Int)], |_, body| {
            let reference = reference_to_g(body, family, invoke_owner);
            let admitted = declaration_reference(&body.arena, body.arena.expr(reference));
            assert!(admitted.is_some(), "{family}");
            None
        });
    }
}
