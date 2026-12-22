//! Checked-FIR contracts for inferred reified intersections.

use super::test_support::checked_function_body;
use super::*;
use crate::types::TyKind;

#[test]
fn flow_intersection_type_argument_preserves_all_bounds_in_checked_fir() {
    let (body, index) = checked_function_body(
        "// LANGUAGE: -ProhibitIntersectionReifiedTypeParameter\n\
         interface A\n\
         interface B\n\
         inline fun <reified K> select(x: K): K where K : A, K : B = x\n\
         @Suppress(\"TYPE_INTERSECTION_AS_REIFIED_WARNING\")\n\
         fun test(value: Any) { if (value is A && value is B) select(value) }\n",
        "test",
    );
    let call = (0..body.expression_count())
        .find_map(|raw| {
            let FirExprKind::Call(call) = &body.expr(FirExprId::from_raw(raw as u32))?.kind else {
                return None;
            };
            let target = call.target.module()?;
            (index.callable_name(target) == Some("select")).then_some(call)
        })
        .expect("intersection-constrained generic call");
    let [substitution] = call.substitutions.as_ref() else {
        panic!("select must publish its inferred reified type argument")
    };
    assert_eq!(substitution.value.get(), Ty::obj("A"));
    assert_eq!(
        substitution
            .additional_bounds
            .iter()
            .map(|bound| bound.get())
            .collect::<Vec<_>>(),
        vec![Ty::obj("B")]
    );
    let [FirCallArgument::Expression {
        conversion:
            Some(FirConversion {
                kind: FirConversionKind::SmartCast { to, .. },
                ..
            }),
        ..
    }] = call.arguments.as_ref()
    else {
        panic!("the argument must retain its primary intersection projection")
    };
    assert_eq!(to.get(), Ty::obj("A"));
}

#[test]
fn reified_intersection_argument_records_its_common_supertype() {
    let (body, index) = checked_function_body(
        "// LANGUAGE: -ProhibitIntersectionReifiedTypeParameter\n\
         interface X\n\
         interface Y\n\
         object A : X, Y\n\
         object B : X, Y\n\
         fun <T> sel(left: T, right: T): T = left\n\
         inline fun <reified T> T.keep(): T = this\n\
         @Suppress(\"TYPE_INTERSECTION_AS_REIFIED_WARNING\")\n\
         fun run() { sel(A, B).keep() }\n",
        "run",
    );
    let call = (0..body.expression_count())
        .find_map(|raw| {
            let FirExprKind::Call(call) = &body.expr(FirExprId::from_raw(raw as u32))?.kind else {
                return None;
            };
            let target = call.target.module()?;
            (index.callable_name(target) == Some("keep")).then_some(call)
        })
        .expect("reified extension call");
    let [substitution] = call.substitutions.as_ref() else {
        panic!("keep must publish its reified type argument")
    };
    assert!(substitution.reified);
    assert!(
        matches!(substitution.value.get().kind(), TyKind::Intersection(parts) if parts.len() == 2),
        "the semantic argument stays the intersection, got {:?}",
        substitution.value.get()
    );
    assert_eq!(substitution.reified_runtime.get(), Ty::obj("kotlin/Any"));
}

#[test]
fn explicit_cast_argument_to_reified_parameter_has_no_duplicate_smart_cast() {
    let argument_conversion = |source: &str, callee: &str| {
        let (body, index) = checked_function_body(source, "test");
        let call = (0..body.expression_count())
            .find_map(|raw| {
                let FirExprKind::Call(call) = &body.expr(FirExprId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                let target = call.target.module()?;
                (index.callable_name(target) == Some(callee)).then_some(call)
            })
            .unwrap_or_else(|| panic!("expected call to {callee}"));
        let [FirCallArgument::Expression { conversion, .. }] = call.arguments.as_ref() else {
            panic!("expected one expression argument for {callee}");
        };
        *conversion
    };

    assert_eq!(
        argument_conversion(
            "inline fun <reified T> take(value: T): T = value\n\
             inline fun <reified T> test(x: Any): T = take(x as T)\n",
            "take",
        ),
        None
    );

    let smart_cast = argument_conversion(
        "inline fun <reified T> take(value: T): T = value\n\
         inline fun <reified T> test(x: Any): T? = if (x is T) take<T>(x) else null\n",
        "take",
    );
    assert!(
        matches!(
            smart_cast,
            Some(FirConversion {
                kind: FirConversionKind::SmartCast { to, .. },
                ..
            }) if to.get().is_ty_param()
        ),
        "expected smart cast to type parameter T, got {smart_cast:?}"
    );

    let (body, _) = checked_function_body(
        "inline fun <reified T, R> test(x: Any, block: (T) -> R): R = block(x as T)\n",
        "test",
    );
    let invoke = (0..body.expression_count())
        .find_map(
            |raw| match &body.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::FunctionInvoke { arguments, .. } => Some(arguments),
                _ => None,
            },
        )
        .expect("expected function invoke in test");
    let [FirCallArgument::Expression { conversion, .. }] = invoke.as_ref() else {
        panic!("expected one expression argument for function invoke");
    };
    assert_eq!(*conversion, None);
}
