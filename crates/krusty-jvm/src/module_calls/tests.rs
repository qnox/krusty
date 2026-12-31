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
            forwarder: None,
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
            kind: IrSuperCallKind::PropertySetter(
                krusty::fir::ResolvedPropertyOverrideTarget::Module(property_id),
            ),
            name: "setY".to_string(),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            interface: false,
            realization: MemberRealization::Dispatch,
            descriptor: "(I)V".to_string(),
            declaration: None,
            forwarder: None,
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
            forwarder: None,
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
