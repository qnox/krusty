use super::*;
use krusty::ir::{Callee, IrClass, IrFunction, SameModuleInlining};
use krusty::types::InlineParameterModifier;

#[test]
fn inline_arguments_follow_each_recorded_call_kind_and_modifier() {
    let mut ir = IrFile::default();
    ir.set_same_module_inlining(SameModuleInlining::CompiledBodies);
    let function_type = Ty::fun(vec![], Ty::Unit);
    let add_callee = |ir: &mut IrFile, name: &str, arity: usize| {
        ir.add_fun(IrFunction {
            name: name.into(),
            params: vec![function_type; arity],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None; arity],
        })
    };
    let static_callee = add_callee(&mut ir, "apply", 1);
    let method_callee = add_callee(&mut ir, "accept", 2);
    let mut owner = IrClass::synthetic(krusty::types::type_name("CallbackOwner"));
    owner.methods.push(method_callee);
    let class = ir.add_class(owner);
    let classpath = ir.add_expr(IrExpr::UnitInstance);
    let same_module = ir.add_expr(IrExpr::UnitInstance);
    let compiled = ir.add_expr(IrExpr::UnitInstance);
    let noinline = ir.add_expr(IrExpr::UnitInstance);
    let ordinary = ir.add_expr(IrExpr::UnitInstance);
    for (argument, classpath_site) in [(classpath, true), (same_module, false), (ordinary, false)] {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(static_callee)),
            dispatch_receiver: None,
            args: vec![argument],
        });
        if classpath_site {
            ir.inline_call_sites.insert(call);
        } else if argument == same_module {
            ir.module_inline_calls.insert(call);
        }
    }
    let overlapping = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(static_callee)),
        dispatch_receiver: None,
        args: vec![ordinary],
    });
    ir.inline_call_sites.insert(overlapping);
    ir.record_compiled_inline_call(overlapping, static_callee);

    let call = ir.add_expr(IrExpr::MethodCall {
        class,
        index: 0,
        receiver: ordinary,
        args: vec![Some(compiled), Some(noinline)],
        type_arguments: Box::default(),
    });
    ir.record_compiled_inline_call(call, method_callee);
    ir.call_declared_params
        .insert(call, vec![function_type; 2].into());
    ir.call_inline_modifiers.insert(
        call,
        vec![
            InlineParameterModifier::Crossinline,
            InlineParameterModifier::Noinline,
        ]
        .into(),
    );

    for argument in [classpath, same_module, compiled] {
        assert!(inline_call_argument(&ir, argument));
    }
    for argument in [noinline, ordinary] {
        assert!(!inline_call_argument(&ir, argument));
    }
}

#[test]
fn external_inline_call_arguments_distinguish_inline_noinline_generic_and_receivers() {
    use krusty::backend::CheckedBackendCallables;
    use krusty::fir::ExternalCallableId;
    use krusty::libraries::{
        ExternalCallableKind, ExternalCallableRealization, InlineKind, LibraryCallable,
    };
    use krusty::types::type_name;

    struct TestCallables(Vec<(ExternalCallableId, ExternalCallableRealization)>);

    impl krusty::symbol_source::SymbolSource for TestCallables {
        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<ExternalCallableRealization> {
            self.0
                .iter()
                .find(|(id, _)| *id == identity)
                .map(|(_, realization)| realization.clone())
        }
    }

    let make_realization = |kind: ExternalCallableKind,
                            declared: Vec<Ty>,
                            modifiers: Box<[InlineParameterModifier]>,
                            source_receiver: Option<Ty>| {
        let mut callable = LibraryCallable::library(
            type_name("dep/DepKt"),
            "fn",
            declared.clone(),
            Ty::Unit,
            Ty::Unit,
            "()V",
        );
        callable.inline = InlineKind::CanInline;
        callable.declared_params = Some(declared.into_boxed_slice());
        callable.inline_modifiers = modifiers;
        callable.source_receiver = source_receiver;
        ExternalCallableRealization {
            callable,
            kind,
            declaration_owner: None,
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        }
    };

    let mut ir = IrFile::default();
    let fun_ty = Ty::fun(vec![], Ty::Unit);
    let generic_t = Ty::ty_param("T", Ty::nullable(Ty::obj_name(krusty::types::wk::any())));
    let inlined_arg = ir.add_expr(IrExpr::UnitInstance);
    let noinline_default_arg = ir.add_expr(IrExpr::UnitInstance);
    let generic_arg = ir.add_expr(IrExpr::UnitInstance);
    let ext_fun_receiver = ir.add_expr(IrExpr::UnitInstance);
    let ext_generic_receiver = ir.add_expr(IrExpr::UnitInstance);
    let trailing_arg = ir.add_expr(IrExpr::UnitInstance);

    let add_call = |ir: &mut IrFile,
                    target: ExternalCallableId,
                    dispatch_receiver: Option<ExprId>,
                    args: Vec<ExprId>,
                    defaults: Vec<u32>| {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target,
                default_provider: None,
                params: vec![fun_ty; args.len()],
                ret: Ty::Unit,
                substitutions: Vec::new(),
                defaults,
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver,
            args,
        });
        ir.inline_call_sites.insert(call);
        call
    };

    let t_mixed = ExternalCallableId::from_raw(1);
    let t_default_noinline = ExternalCallableId::from_raw(2);
    let t_ext_fun = ExternalCallableId::from_raw(3);
    let t_ext_generic = ExternalCallableId::from_raw(4);

    add_call(
        &mut ir,
        t_mixed,
        None,
        vec![generic_arg, inlined_arg],
        vec![],
    );
    add_call(
        &mut ir,
        t_default_noinline,
        None,
        vec![noinline_default_arg],
        vec![0],
    );
    let ext_fun_call = add_call(
        &mut ir,
        t_ext_fun,
        Some(ext_fun_receiver),
        vec![trailing_arg],
        vec![],
    );
    ir.ext_call_source_receiver.insert(ext_fun_call, fun_ty);
    add_call(
        &mut ir,
        t_ext_generic,
        Some(ext_generic_receiver),
        vec![],
        vec![],
    );

    let provider = TestCallables(vec![
        (
            t_mixed,
            make_realization(
                ExternalCallableKind::TopLevel,
                vec![generic_t, fun_ty],
                Box::new([InlineParameterModifier::None, InlineParameterModifier::None]),
                None,
            ),
        ),
        (
            t_default_noinline,
            make_realization(
                ExternalCallableKind::TopLevel,
                vec![Ty::Boolean, fun_ty],
                Box::new([
                    InlineParameterModifier::None,
                    InlineParameterModifier::Noinline,
                ]),
                None,
            ),
        ),
        (
            t_ext_fun,
            make_realization(
                ExternalCallableKind::Extension,
                vec![fun_ty, fun_ty],
                Box::new([InlineParameterModifier::Noinline]),
                Some(fun_ty),
            ),
        ),
        (
            t_ext_generic,
            make_realization(
                ExternalCallableKind::Extension,
                vec![generic_t],
                Box::new([]),
                Some(generic_t),
            ),
        ),
    ]);
    let callables = CheckedBackendCallables::freeze(&ir, &provider)
        .expect("external test callables freeze cleanly");
    crate::inline_parameters::publish_external_inline_calls(&mut ir, &callables);

    assert!(inline_call_argument(&ir, inlined_arg));
    assert!(inline_call_argument(&ir, ext_fun_receiver));
    assert!(!inline_call_argument(&ir, noinline_default_arg));
    assert!(!inline_call_argument(&ir, generic_arg));
    assert!(!inline_call_argument(&ir, trailing_arg));
    assert!(!inline_call_argument(&ir, ext_generic_receiver));
}
