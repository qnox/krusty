//! Checked local value parameters never include the lifted capture or extension-receiver prefix.

use super::*;

#[test]
fn a_local_call_with_a_mismatched_checked_parameter_count_is_rejected() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(4));
    let callable = body.allocate_local_callable();
    let declaration = crate::fir::BodyLocalCallableDeclarationId::new(body.owner(), 0);
    let mut nested = FirBody::new_local(body.owner(), callable);
    nested.set_debug_name("local");
    nested.set_result_type(resolved(Ty::Int));
    nested.set_implicit_return();
    let value = nested.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(42)),
    });
    let result = nested.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(value),
    });
    nested.push_root(result);
    let function = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::LocalFunction {
            declaration,
            callable,
            suspend: false,
            operator: false,
            tailrec: false,
            body: Box::new(nested),
        },
    });
    body.push_root(function);
    let target = FirLocalCallableRef {
        body_depth: 0,
        callable,
        declaration: Some(declaration),
        external_capture_arguments: None,
    };
    let call = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::LocalCall {
            target: target.clone(),
            extension_receiver: None,
            arguments: Box::new([]),
            parameter_types: Box::new([resolved(Ty::Int)]),
            type_arguments: Box::new([]),
        },
    });
    let result = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(call),
    });
    body.push_root(result);
    let result = lower_body(
        body,
        &ResolvedModuleIndex::default(),
        &mut IrFile::default(),
    );
    assert_eq!(
        result.unwrap_err(),
        crate::fir_lower::FirLoweringFailure::MalformedLocalCallParameters {
            target,
            checked: 1,
            declared: 0,
        }
    );
}

#[test]
fn generic_local_function_calls_record_type_arguments_and_validate() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun <T> outer(outerValue: T): String {\n\
             fun <R> localId(value: R, tag: String = \"d\"): String = \"$value:$tag\"\n\
             fun <S : T> forwardOuter(value: S): String = localId(value)\n\
             val direct = localId<Int>(42, \"x\")\n\
             val defaulted = localId(\"ok\")\n\
             return direct + defaulted + forwardOuter(outerValue)\n\
         }\n",
        "GenericLocalCalls",
    );
    assert_eq!(ir.validate_semantic_contracts(), Ok(()));
    let outer_fn = ir
        .functions
        .iter()
        .position(|function| function.name == "outer")
        .expect("outer function") as u32;
    let names = ir
        .functions
        .iter()
        .enumerate()
        .map(|(idx, function)| format!("{idx}:{}", function.name))
        .collect::<Vec<_>>();
    let forward_fn =
        ir.functions
            .iter()
            .position(|function| function.name.contains("forwardOuter"))
            .unwrap_or_else(|| panic!("forwardOuter function among {names:?}")) as u32;
    let outer_t = ir.signatures[&outer_fn]
        .declared_type_parameters()
        .next()
        .expect("outer declares T")
        .semantic_name
        .as_str();
    let forward_s = ir.signatures[&forward_fn]
        .declared_type_parameters()
        .next()
        .expect("forwardOuter declares S")
        .semantic_name
        .as_str();
    let has_direct_int = ir.exprs.iter().any(|expr| {
        matches!(
            expr,
            IrExpr::Call { callee, .. }
                if matches!(&**callee, Callee::Local { type_arguments, .. } if type_arguments.as_ref() == [Ty::Int])
        )
    });
    assert!(
        has_direct_int,
        "direct generic local call must record [Int]"
    );
    let has_defaulted_string = ir.exprs.iter().any(|expr| {
        matches!(
            expr,
            IrExpr::Call { callee, .. }
                if matches!(&**callee, Callee::LocalWithDefaults { type_arguments, .. } if type_arguments.as_ref() == [Ty::String])
        )
    });
    assert!(
        has_defaulted_string,
        "defaulted generic local call must record [String]"
    );
    let has_forwarded_s = ir.exprs.iter().any(|expr| {
        matches!(
            expr,
            IrExpr::Call { callee, .. }
                if matches!(
                    &**callee,
                    Callee::LocalWithDefaults { type_arguments, .. }
                        if matches!(
                            type_arguments.as_ref(),
                            [ty] if matches!(
                                ty.kind(),
                                crate::types::TyKind::TyParam(name, _) if name.as_str() == forward_s
                            )
                        )
                )
        )
    });
    assert!(
        has_forwarded_s,
        "forwardOuter call to localId must record [S]"
    );
    let has_outer_t = ir.exprs.iter().any(|expr| {
        matches!(
            expr,
            IrExpr::Call { callee, .. }
                if matches!(
                    &**callee,
                    Callee::Local { type_arguments, .. }
                        if matches!(
                            type_arguments.as_ref(),
                            [ty] if matches!(
                                ty.kind(),
                                crate::types::TyKind::TyParam(name, _) if name.as_str() == outer_t
                            )
                        )
                )
        )
    });
    assert!(has_outer_t, "outer call to forwardOuter must record [T]");
}

#[test]
fn checked_local_call_type_arguments_rejects_missing_and_duplicate_slots() {
    use crate::fir::{
        DeclarationId, FirTypeSubstitution, ResolvedModuleIndex, ResolvedTy,
        ResolvedTypeParameterFlags,
    };
    use crate::ir::{IrFunction, IrGenericSig, IrTypeParameter};

    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let mut index = ResolvedModuleIndex::default();
    let param = index
        .publish_type_parameter(
            DeclarationId::from_raw(0),
            0,
            "T",
            "demo.f::T",
            ResolvedTypeParameterFlags::default(),
            [(any, false)],
        )
        .unwrap();
    let mut ir = IrFile::default();
    let fun_id = ir.add_fun(IrFunction {
        name: "f".to_owned(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.signatures.insert(
        fun_id,
        IrGenericSig {
            type_params: vec![IrTypeParameter {
                name: "T".to_owned(),
                semantic_name: "demo.f::T".to_owned(),
                bounds: vec![(any, false)],
                variance: crate::types::TypeVariance::Invariant,
                reified: false,
                captured_from_enclosing: false,
                erased_upper_bound: Some(any),
            }],
            params: Vec::new(),
            ret: Some(Ty::Unit),
            supers: Vec::new(),
        },
    );

    let missing =
        crate::fir_lower::source_calls::checked_local_call_type_arguments(&ir, &index, fun_id, &[])
            .unwrap_err();
    assert_eq!(
        missing,
        crate::fir_lower::FirLoweringFailure::MissingLocalTypeArguments {
            function: fun_id,
            expected: 1,
            actual: 0,
        }
    );

    let int_sub = FirTypeSubstitution {
        parameter: crate::fir::FirTypeParameterRef::Module(param),
        reified: false,
        value: ResolvedTy::new(Ty::Int).unwrap(),
        reified_runtime: ResolvedTy::new(Ty::Int).unwrap(),
        additional_bounds: Box::new([]),
    };
    let duplicate = crate::fir_lower::source_calls::checked_local_call_type_arguments(
        &ir,
        &index,
        fun_id,
        &[int_sub.clone(), int_sub],
    )
    .unwrap_err();
    assert_eq!(
        duplicate,
        crate::fir_lower::FirLoweringFailure::DuplicateLocalTypeArgument {
            function: fun_id,
            parameter: "demo.f::T".to_owned(),
        }
    );
}
