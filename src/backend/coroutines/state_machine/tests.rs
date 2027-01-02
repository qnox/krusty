use super::*;
use crate::fir::{ExternalCallableId, ExternalPropertyId};
use crate::ir::for_each_child;

fn runtime(result: Ty) -> crate::ir::IrCoroutineRuntime {
    crate::ir::IrCoroutineRuntime {
        suspended: ExternalPropertyId::from_raw(0),
        throw_on_failure: ExternalCallableId::from_raw(0),
        throw_on_failure_receiver: result,
        create_failure: ExternalCallableId::from_raw(3),
        result_constructor: ExternalCallableId::from_raw(4),
        result_value: ExternalPropertyId::from_raw(2),
        resume_with: ExternalCallableId::from_raw(1),
        resume_with_declared_parameter: result,
        resume_with_declared_result: Ty::Unit,
        context: ExternalPropertyId::from_raw(1),
        context_getter: ExternalCallableId::from_raw(2),
        context_ty: Ty::obj_name(type_name("kotlin/coroutines/CoroutineContext")),
        context_receiver_ty: Ty::obj_name(wk::continuation()),
        launch_continuation: None,
        base: None,
    }
}

/// A generated `resumeWith` runs the machine in a `try` and then tests for the suspension marker.
/// Both are statements a backend lowers by their checked type, which no source checker recorded.
#[test]
fn a_generated_resume_types_its_conditional_and_try_statements() {
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let machine_result_ty = Ty::obj_args_name(type_name("kotlin/Result"), &[any]);
    let completion_result_ty = Ty::obj_args_name(type_name("kotlin/Result"), &[Ty::Int]);
    let mut ir = IrFile::default();
    let class = ir.add_class(IrClass::synthetic(type_name("machine/Continuation")));
    ir.classes[class as usize].fields = vec![
        IrField::new(
            "completion".to_string(),
            Ty::obj_args_name(wk::continuation(), &[Ty::Int]),
        ),
        IrField::new("result".to_string(), machine_result_ty),
    ];

    let resume = build_resume_with(
        &mut ir,
        ResumeContract {
            class,
            runtime: runtime(machine_result_ty),
            machine_result_ty,
            completion_result_ty,
            any,
            completion_field: 0,
            result_field: 1,
        },
    )
    .expect("a resumeWith over a completion field");

    let mut pending = vec![ir.functions[resume as usize]
        .body
        .expect("a generated body")];
    let mut statements = Vec::new();
    while let Some(node) = pending.pop() {
        if matches!(
            ir.exprs[node as usize],
            IrExpr::When { .. } | IrExpr::Try { .. }
        ) {
            statements.push(ir.checked_type(node));
        }
        for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
    }
    assert_eq!(statements, [Some(Ty::Unit), Some(Ty::Unit)]);
}

#[test]
fn adopt_captured_type_parameters_preserves_authoritative_multi_bounds_and_transitive_bounds() {
    let mut ir = IrFile::default();
    let iface = ir.add_class({
        let mut class = IrClass::synthetic(type_name("sample/Mark"));
        class.is_interface = true;
        class
    });
    let _ = iface;
    let base = ir.add_class(IrClass::synthetic(type_name("sample/Base")));
    let _ = base;

    let mark_ty = Ty::obj_name(type_name("sample/Mark"));
    let base_ty = Ty::obj_name(type_name("sample/Base"));
    let list_u = Ty::obj_args_name(
        type_name("kotlin/collections/List"),
        &[Ty::ty_param(
            "fn:U",
            Ty::obj_name(type_name("kotlin/Number")),
        )],
    );
    let param_t = IrTypeParameter {
        name: "T".to_string(),
        semantic_name: "fn:T".to_string(),
        bounds: vec![(mark_ty, true), (base_ty, false), (list_u, true)],
        erased_upper_bound: Some(base_ty),
        variance: crate::types::TypeVariance::Invariant,
        reified: false,
        captured_from_enclosing: true,
    };
    let param_u = IrTypeParameter {
        name: "U".to_string(),
        semantic_name: "fn:U".to_string(),
        bounds: vec![(Ty::obj_name(type_name("kotlin/Number")), false)],
        erased_upper_bound: Some(Ty::obj_name(type_name("kotlin/Number"))),
        variance: crate::types::TypeVariance::Invariant,
        reified: false,
        captured_from_enclosing: true,
    };
    ir.signatures.insert(
        99,
        IrGenericSig {
            type_params: vec![param_t, param_u],
            params: Vec::new(),
            ret: None,
            supers: Vec::new(),
        },
    );

    let mut adopted = Vec::new();
    let shallow_t = Ty::ty_param("fn:T", Ty::nullable(Ty::obj_name(wk::any())));
    adopt_captured_type_parameters(&ir, 99, &mut adopted, std::iter::once(shallow_t));

    assert_eq!(adopted.len(), 2);
    assert_eq!(adopted[0].semantic_name, "fn:T");
    assert!(!adopted[0].captured_from_enclosing);
    assert_eq!(
        adopted[0].bounds,
        vec![(mark_ty, true), (base_ty, false), (list_u, true)]
    );
    assert_eq!(adopted[0].erased_upper_bound, Some(base_ty));

    assert_eq!(adopted[1].semantic_name, "fn:U");
    assert!(!adopted[1].captured_from_enclosing);
    assert_eq!(
        adopted[1].bounds,
        vec![(Ty::obj_name(type_name("kotlin/Number")), false)]
    );
}

fn declared(name: &str, semantic: &str, bounds: Vec<(Ty, bool)>) -> IrTypeParameter {
    IrTypeParameter {
        name: name.to_string(),
        semantic_name: semantic.to_string(),
        erased_upper_bound: crate::ir::erased_upper_bound(&bounds),
        bounds,
        variance: crate::types::TypeVariance::Invariant,
        reified: false,
        captured_from_enclosing: false,
    }
}

fn publish(ir: &mut IrFile, type_params: Vec<IrTypeParameter>) {
    ir.signatures.insert(
        99,
        IrGenericSig {
            type_params,
            params: Vec::new(),
            ret: None,
            supers: Vec::new(),
        },
    );
}

#[test]
fn adopt_captured_type_parameters_copies_declared_bounds_and_keeps_later_bound() {
    let tag_ty = Ty::obj_name(type_name("ext/Tag"));
    let owner_ty = Ty::obj_name(type_name("ext/Owner"));
    let nested_v = Ty::ty_param("ext:V", Ty::obj_name(type_name("kotlin/Comparable")));
    let box_v = Ty::obj_args_name(type_name("ext/Box"), &[nested_v]);
    let comparable = Ty::obj_name(type_name("kotlin/Comparable"));

    let mut ir = IrFile::default();
    publish(
        &mut ir,
        vec![
            declared(
                "W",
                "ext:W",
                vec![(tag_ty, true), (owner_ty, false), (box_v, false)],
            ),
            declared("V", "ext:V", vec![(comparable, false)]),
        ],
    );

    let shallow_w = Ty::ty_param("ext:W", Ty::nullable(Ty::obj_name(wk::any())));
    let mut adopted = Vec::new();
    adopt_captured_type_parameters(&ir, 99, &mut adopted, std::iter::once(shallow_w));

    assert_eq!(adopted.len(), 2);
    assert_eq!(adopted[0].semantic_name, "ext:W");
    assert_eq!(
        adopted[0].bounds,
        vec![(tag_ty, true), (owner_ty, false), (box_v, false)]
    );
    assert_eq!(adopted[0].erased_upper_bound, Some(owner_ty));

    assert_eq!(adopted[1].semantic_name, "ext:V");
    assert_eq!(adopted[1].bounds, vec![(comparable, false)]);
}

#[test]
fn adopted_captured_type_parameters_deduplicate_by_identity_and_keep_source_names() {
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let bound_key = crate::types::declaration_type_parameter(99, 0, 10, 1, "B");
    let captured_key = crate::types::declaration_type_parameter(99, 0, 10, 0, "E");
    let bound_param = Ty::ty_param(bound_key, any);
    let shallow_param = Ty::ty_param(captured_key, any);
    let bounded_param = Ty::ty_param(
        captured_key,
        Ty::obj_args_name(type_name("sample/Pair"), &[shallow_param, bound_param]),
    );
    let definitely_non_null = Ty::from(crate::types::TyKind::DefinitelyNotNull(shallow_param));

    let mut ir = IrFile::default();
    publish(
        &mut ir,
        vec![
            declared(
                "E",
                captured_key,
                vec![(
                    Ty::obj_args_name(type_name("sample/Pair"), &[shallow_param, bound_param]),
                    false,
                )],
            ),
            declared("B", bound_key, vec![(any, false)]),
        ],
    );
    let mut type_parameters = Vec::new();
    adopt_captured_type_parameters(
        &ir,
        99,
        &mut type_parameters,
        [bounded_param, definitely_non_null, shallow_param].into_iter(),
    );

    assert_eq!(
        type_parameters
            .iter()
            .map(|param| (param.name.as_str(), param.semantic_name.as_str()))
            .collect::<Vec<_>>(),
        vec![("E", captured_key), ("B", bound_key)]
    );
}

/// An inlined body's local typed at the inline function's own parameter holds that parameter's
/// erasure in the frame that contains the expansion: only a parameter some declaration of the frame
/// publishes stays a parameter.
#[test]
fn a_value_typed_at_an_unpublished_inlined_type_parameter_is_stored_at_its_bound() {
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let inlined = Ty::ty_param(
        crate::types::declaration_type_parameter(99, 0, 10, 0, "R"),
        any,
    );
    let mut ir = IrFile::default();
    let function = ir.add_fun(IrFunction {
        name: "receive".to_string(),
        params: Vec::new(),
        ret: any,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    let mut values = HashMap::default();
    values.insert(1, inlined);
    values.insert(2, Ty::nullable(inlined));
    values.insert(3, Ty::Int);

    erase_inlined_type_parameters(&ir, function, &mut values);

    assert_eq!(values[&1], any);
    assert_eq!(values[&2], any);
    assert_eq!(values[&3], Ty::Int);
}
