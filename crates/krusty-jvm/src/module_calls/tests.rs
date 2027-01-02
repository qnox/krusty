use super::{realize_super_calls, ModuleRealizationTarget};
use crate::property_realizations::PropertyRealizations;
use krusty::backend::CheckedBackendCallables;
use krusty::fir::{ExternalCallableId, ResolvedFunctionOverrideTarget};
use krusty::ir::{Callee, IrExpr, IrFile, IrSuperCallKind};
use krusty::libraries::{
    ExternalCallableKind, ExternalCallableRealization, LibraryCallable, MemberRealization,
    NonvirtualCallRealization,
};
use krusty::types::{type_name, Ty};

struct NoClassifiers;

impl krusty::backend::BackendClassifierSource for NoClassifiers {
    fn classifier(
        &self,
        _: krusty::types::TypeName,
    ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
        None
    }
}

fn dependency_super_call(ir: &mut IrFile, target: ExternalCallableId) -> krusty::ir::ExprId {
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Super {
            qualifier: type_name("fixture/Legacy"),
            owner: type_name("fixture/Legacy"),
            dispatch_owner: type_name("fixture/Child"),
            enclosing_dispatch: false,
            kind: IrSuperCallKind::Function,
            name: "value".to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            interface: true,
            realization: MemberRealization::Dispatch,
            descriptor: "()I".to_string(),
            declaration: Some(ResolvedFunctionOverrideTarget::External(target)),
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }),
        dispatch_receiver: Some(receiver),
        args: Vec::new(),
    })
}

#[test]
fn a_dependency_super_call_requires_its_frozen_identity() {
    let mut ir = IrFile::default();
    let target = ExternalCallableId::from_raw(4);
    dependency_super_call(&mut ir, target);

    assert_eq!(
        realize_super_calls(
            &mut ir,
            &NoClassifiers,
            &CheckedBackendCallables::default(),
            &mut PropertyRealizations::default(),
            &mut super::SuperAccessors::default(),
            crate::ir_emit::JvmDefaultMode::default(),
        ),
        Err(ModuleRealizationTarget::DependencyCallable(target))
    );
}

#[test]
fn a_dependency_super_call_uses_its_frozen_nonvirtual_target() {
    let mut ir = IrFile::default();
    let target = ExternalCallableId::from_raw(4);
    let call = dependency_super_call(&mut ir, target);
    let holder = NonvirtualCallRealization {
        owner: type_name("fixture/Legacy$DefaultImpls"),
        descriptor: "(Lfixture/Legacy;)I".to_string(),
    };
    let mut declaration = LibraryCallable::library(
        type_name("fixture/Legacy"),
        "value",
        Vec::new(),
        Ty::Int,
        Ty::Int,
        "()I",
    );
    declaration.owner_is_interface = true;
    declaration.nonvirtual_realization = Some(Box::new(holder.clone()));
    let realization = ExternalCallableRealization {
        callable: declaration,
        kind: ExternalCallableKind::Member,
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
    };
    let mut facts = CheckedBackendCallables::default();
    facts
        .freeze_plugin_super_callables(&ir, |identity| {
            (identity == target).then(|| realization.clone())
        })
        .expect("the selected super declaration has a frozen fact");

    realize_super_calls(
        &mut ir,
        &NoClassifiers,
        &facts,
        &mut PropertyRealizations::default(),
        &mut super::SuperAccessors::default(),
        crate::ir_emit::JvmDefaultMode::default(),
    )
    .expect("the frozen holder realizes the super call");
    let IrExpr::Call {
        callee: call_callee,
        dispatch_receiver: Some(_),
        args,
    } = ir.expr(call)
    else {
        panic!("the legacy super call was not realized as its holder static");
    };
    let Callee::Static {
        owner,
        name,
        descriptor,
        ..
    } = &**call_callee
    else {
        panic!("the legacy super call was not realized as its holder static");
    };
    assert_eq!(*owner, holder.owner);
    assert_eq!(name, "value");
    assert_eq!(descriptor, &holder.descriptor);
    assert!(args.is_empty());
}

#[test]
fn enclosing_super_accessor_publishes_dispatch_line_and_parameter_locals() {
    struct BaseClassifier;
    impl krusty::backend::BackendClassifierSource for BaseClassifier {
        fn classifier(
            &self,
            _: krusty::types::TypeName,
        ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
            None
        }

        fn classifier_declaration_name(
            &self,
            declaration: krusty::libraries::ClassifierDeclarationKey,
        ) -> Option<Option<krusty::types::ClassifierDeclarationName>> {
            (declaration
                == krusty::libraries::ClassifierDeclarationKey::Ordinary(type_name("fixture/Base")))
            .then(|| {
                Some(krusty::types::ClassifierDeclarationName::TopLevel {
                    package: type_name("fixture"),
                    name: "Base".into(),
                })
            })
        }
    }

    let mut ir = IrFile::default();
    let property_id = krusty::fir::PropertyId::from_raw(0);
    ir.referenced_module_properties.insert(
        property_id,
        krusty::ir::IrModuleProperty {
            source: krusty::ir::IrModuleSource {
                source: krusty::fir::SourceFileId::from_raw(0),
                package: type_name("fixture"),
            },
            name: "y".to_string(),
            ty: Ty::Int,
            context_parameters: Vec::new(),
            extension_receiver: None,
            mutable: true,
            owner: Some(type_name("fixture/Base")),
            owner_kind: Some(krusty::ir::IrClassifierKind::Class),
            companion_associated: false,
            companion_owner: None,
            visibility: krusty::types::Visibility::Public,
            setter_visibility: krusty::types::Visibility::Public,
            setter_parameter: Some(krusty::fir::ResolvedParameterIdentity::PropertySetterValue),
            annotations: Box::new([]),
            property_annotations: Box::new([]),
            getter_annotations: Box::new([]),
            setter_annotations: Box::new([]),
            flags: Default::default(),
            actualized_expect: false,
            placement: krusty::ir::IrStaticPlacement::Package,
            compile_time_constant: None,
            overridden_types: Box::new([]),
            type_parameters: Box::new([]),
            owner_type_parameters: Box::new([]),
        },
    );
    let owner_ty = type_name("fixture/Outer");
    let mut owner_class = krusty::ir::IrClass::synthetic(owner_ty);
    owner_class.decl_line = 13;
    ir.add_class(owner_class);

    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let value = ir.add_expr(IrExpr::GetValue(1));
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Super {
            qualifier: type_name("fixture/Base"),
            owner: type_name("fixture/Base"),
            dispatch_owner: owner_ty,
            enclosing_dispatch: true,
            kind: IrSuperCallKind::PropertySetter(property_id),
            name: "setY".to_string(),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            interface: false,
            realization: MemberRealization::Dispatch,
            descriptor: "(I)V".to_string(),
            declaration: None,
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }),
        dispatch_receiver: Some(receiver),
        args: vec![value],
    });
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![call],
        value: None,
    });
    ir.add_fun(krusty::ir::IrFunction {
        name: "call".to_string(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(type_name("fixture/Outer$Inner")),
        param_checks: Vec::new(),
    });

    realize_super_calls(
        &mut ir,
        &BaseClassifier,
        &CheckedBackendCallables::default(),
        &mut PropertyRealizations::default(),
        &mut super::SuperAccessors::default(),
        crate::ir_emit::JvmDefaultMode::default(),
    )
    .expect("enclosing super call realizes cleanly");

    let accessor = ir.classes[0].methods[0];
    let publication = ir
        .generated_function_publication(accessor)
        .expect("enclosing super accessor publishes debug metadata");
    assert_eq!(
        publication.debug,
        krusty::ir::IrGeneratedDeclarationDebug::LocalsOnly
    );
    assert_eq!(
        crate::parameter_names::function_locals(&ir, accessor, &[Ty::obj_name(owner_ty), Ty::Int]),
        Some(vec![Some("$this".to_string()), Some("<set-?>".to_string())])
    );

    let accessor_body = ir.functions[accessor as usize].body.expect("accessor body");
    let IrExpr::Block { stmts, .. } = ir.expr(accessor_body) else {
        panic!("expected accessor block body");
    };
    assert_eq!(ir.dispatch_line(stmts[0]), Some(13));
}

#[test]
fn enclosing_super_accessor_rejects_target_parameter_identity_arity_mismatch() {
    struct BaseClassifier;
    impl krusty::backend::BackendClassifierSource for BaseClassifier {
        fn classifier(
            &self,
            _: krusty::types::TypeName,
        ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
            None
        }

        fn classifier_declaration_name(
            &self,
            declaration: krusty::libraries::ClassifierDeclarationKey,
        ) -> Option<Option<krusty::types::ClassifierDeclarationName>> {
            (declaration
                == krusty::libraries::ClassifierDeclarationKey::Ordinary(type_name("fixture/Base")))
            .then(|| {
                Some(krusty::types::ClassifierDeclarationName::TopLevel {
                    package: type_name("fixture"),
                    name: "Base".into(),
                })
            })
        }
    }

    let mut ir = IrFile::default();
    let owner_ty = type_name("fixture/Outer");
    ir.add_class(krusty::ir::IrClass::synthetic(owner_ty));

    let target = krusty::fir::CallableId::from_raw(1);
    ir.referenced_module_callables.insert(
        target,
        krusty::ir::IrModuleCallable {
            source: krusty::ir::IrModuleSource {
                source: krusty::fir::SourceFileId::from_raw(0),
                package: type_name("fixture"),
            },
            name: "f".into(),
            owner: Some(type_name("fixture/Base")),
            owner_kind: Some(krusty::ir::IrClassifierKind::Class),
            visibility: krusty::types::Visibility::Public,
            flags: Default::default(),
            parameters: vec![Ty::Int].into_boxed_slice(),
            vararg_parameter: None,
            default_parameters: Box::new([]),
            type_parameters: Box::new([]),
            owner_type_parameters: Box::new([]),
            parameter_identities: vec![krusty::ir::IrParameterIdentity::source("x")]
                .into_boxed_slice(),
            result: Ty::Unit,
            annotations: Box::new([]),
            placement: krusty::ir::IrStaticPlacement::Package,
            overridden_results: Box::new([]),
            overridden_declarations: Box::new([]),
        },
    );

    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let arg0 = ir.add_expr(IrExpr::GetValue(1));
    let arg1 = ir.add_expr(IrExpr::GetValue(2));
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Super {
            qualifier: type_name("fixture/Base"),
            owner: type_name("fixture/Base"),
            dispatch_owner: owner_ty,
            enclosing_dispatch: true,
            kind: IrSuperCallKind::Function,
            name: "f".to_string(),
            params: vec![Ty::Int, Ty::String],
            ret: Ty::Unit,
            interface: false,
            realization: MemberRealization::Dispatch,
            descriptor: "(ILjava/lang/String;)V".to_string(),
            declaration: Some(ResolvedFunctionOverrideTarget::Module(target)),
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }),
        dispatch_receiver: Some(receiver),
        args: vec![arg0, arg1],
    });
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![call],
        value: None,
    });
    ir.add_fun(krusty::ir::IrFunction {
        name: "call".to_string(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(type_name("fixture/Outer$Inner")),
        param_checks: Vec::new(),
    });

    let err = realize_super_calls(
        &mut ir,
        &BaseClassifier,
        &CheckedBackendCallables::default(),
        &mut PropertyRealizations::default(),
        &mut super::SuperAccessors::default(),
        crate::ir_emit::JvmDefaultMode::default(),
    )
    .expect_err("mismatched parameter identity arity must not fall back");
    assert_eq!(err, ModuleRealizationTarget::Callable(target));
}

#[test]
fn super_calls_preserve_jvm_name_for_same_file_and_sibling_members() {
    let mut ir = IrFile::default();
    let value_class = type_name("fixture/V");
    ir.insert_external_value_class_name(value_class, Ty::String);

    let sibling_plain = krusty::fir::CallableId::from_raw(10);
    let sibling_value = krusty::fir::CallableId::from_raw(11);
    let same_file_plain = krusty::fir::CallableId::from_raw(12);
    let jvm_name_annotation = Box::new([krusty::ir::IrHeaderAnnotation {
        identity: krusty::types::wk::jvm_name(),
        string_arguments: Box::new(["jn".into()]),
    }]);

    let make_callable = |name: &str, param: Ty, ret: Ty| krusty::ir::IrModuleCallable {
        source: krusty::ir::IrModuleSource {
            source: krusty::fir::SourceFileId::from_raw(0),
            package: type_name("fixture"),
        },
        name: name.into(),
        owner: Some(type_name("fixture/Base")),
        owner_kind: Some(krusty::ir::IrClassifierKind::Class),
        visibility: krusty::types::Visibility::Public,
        flags: Default::default(),
        parameters: vec![param].into_boxed_slice(),
        vararg_parameter: None,
        default_parameters: Box::new([]),
        type_parameters: Box::new([]),
        owner_type_parameters: Box::new([]),
        parameter_identities: vec![krusty::ir::IrParameterIdentity::source("v")].into_boxed_slice(),
        result: ret,
        annotations: jvm_name_annotation.clone(),
        placement: krusty::ir::IrStaticPlacement::Package,
        overridden_results: Box::new([]),
        overridden_declarations: Box::new([]),
    };
    ir.referenced_module_callables
        .insert(sibling_plain, make_callable("jn0", Ty::String, Ty::String));
    ir.referenced_module_callables.insert(
        sibling_value,
        make_callable("jnv0", Ty::obj_name(value_class), Ty::obj_name(value_class)),
    );

    let local_fn = ir.add_fun(krusty::ir::IrFunction {
        name: "jn".to_string(),
        params: vec![Ty::String],
        ret: Ty::String,
        body: None,
        is_static: false,
        dispatch_receiver: Some(type_name("fixture/LocalBase")),
        param_checks: Vec::new(),
    });
    ir.checked_callable_functions
        .insert(same_file_plain, local_fn);

    let mut add_super = |owner: TypeName, name: &str, ty: Ty, target: krusty::fir::CallableId| {
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let arg = ir.add_expr(IrExpr::GetValue(1));
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Super {
                qualifier: owner,
                owner,
                dispatch_owner: type_name("fixture/C"),
                enclosing_dispatch: false,
                kind: IrSuperCallKind::Function,
                name: name.to_string(),
                params: vec![ty],
                ret: ty,
                interface: false,
                realization: MemberRealization::Dispatch,
                descriptor: String::new(),
                declaration: Some(ResolvedFunctionOverrideTarget::Module(target)),
                delegated_results: None,
                defaults: Vec::new(),
                source_member: None,
            }),
            dispatch_receiver: Some(receiver),
            args: vec![arg],
        })
    };

    let c_sibling_plain = add_super(type_name("fixture/Base"), "jn0", Ty::String, sibling_plain);
    let c_sibling_value = add_super(
        type_name("fixture/Base"),
        "jnv0",
        Ty::obj_name(value_class),
        sibling_value,
    );
    let c_same_file = add_super(
        type_name("fixture/LocalBase"),
        "jn0",
        Ty::String,
        same_file_plain,
    );

    realize_super_calls(
        &mut ir,
        &NoClassifiers,
        &CheckedBackendCallables::default(),
        &mut PropertyRealizations::default(),
        &mut super::SuperAccessors::default(),
        crate::ir_emit::JvmDefaultMode::default(),
    )
    .expect("super calls with @JvmName realize cleanly");

    let special = |expr: krusty::ir::ExprId| match ir.expr(expr) {
        IrExpr::Call { callee, .. } => match &**callee {
            Callee::Special {
                name, descriptor, ..
            } => (name.clone(), descriptor.clone()),
            other => panic!("expected Callee::Special, got {other:?}"),
        },
        other => panic!("expected call, got {other:?}"),
    };
    assert_eq!(
        special(c_sibling_plain),
        (
            "jn".to_string(),
            "(Ljava/lang/String;)Ljava/lang/String;".to_string()
        )
    );
    let (mangled_name, mangled_desc) = special(c_sibling_value);
    assert!(
        mangled_name.starts_with("jn-"),
        "expected @JvmName value-class member to start with jn-, got {mangled_name}"
    );
    assert_eq!(mangled_desc, "(Ljava/lang/String;)Ljava/lang/String;");
    assert_eq!(
        special(c_same_file),
        (
            "jn".to_string(),
            "(Ljava/lang/String;)Ljava/lang/String;".to_string()
        )
    );
}
