//! A callable reference to a `demo` declaration lowers through the exact provider declaration the
//! unit froze for it.

use super::demo_package::{demo, Body, T};
use super::{base, local_symbol, public_symbol, validated};
use crate::ir::IrExpr;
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
pub(super) fn reference_to_g(body: &mut Body, family: &str, invoke_owner: &str) -> KlibIrExprId {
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
fn a_reflective_reference_lowers_through_its_frozen_provider_declaration() {
    let demo = demo(
        &[("f", &[], T::Unit), ("g", &[T::Int], T::Int)],
        |name, body| {
            if name == "g" {
                let value = body.param(0);
                return Some(vec![body.ret(value)]);
            }
            let reference = reference_to_g(
                body,
                "kotlin/reflect/KFunction1",
                "kotlin/reflect/KFunction1",
            );
            Some(vec![KlibIrStatement::Expression(reference)])
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower_referencing(&mut unit, "f", &["g"], &["g"])
        .expect("the reference lowers");
    validated(unit.ir());
    let references = unit
        .ir()
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::CallableReference(reference) => Some(reference),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [reference] = references.as_slice() else {
        panic!("one callable reference: {}", references.len())
    };
    assert_eq!(reference.function_type, Ty::fun(vec![Ty::Int], Ty::Int));

    let mut unfrozen = DependencyBodyUnit::default();
    let decline = demo
        .lower(&mut unfrozen, "f", &["g"])
        .expect_err("an unfrozen reference target declines");
    assert_eq!(
        decline.to_string(),
        "the KLIB body of `demo.f` (it uses a callable reference without an exact provider declaration)"
    );
}
