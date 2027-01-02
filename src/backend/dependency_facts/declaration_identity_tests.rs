//! Declaration evidence must not become an executable dependency use.

use super::*;

#[test]
fn inherited_member_identity_does_not_root_its_body() {
    let ir = crate::ir::IrFile::default();
    let references_before = references::referenced_dependencies(&ir);
    let identity = ExternalCallableId::from_raw(7);
    let (_, declaration) = crate::libraries::klib_body_class_fixture::generic_member_declaration();
    let mut facts = CheckedBackendCallables::default();
    facts
        .freeze_declaration_identities([identity], |_| Ok(Some(declaration.clone())))
        .unwrap();
    assert_eq!(facts.declaration_identity(identity), Some(&declaration));
    assert!(facts.callable(identity).is_none());
    assert!(facts.klib_body_callables().is_empty());
    assert_eq!(references::referenced_dependencies(&ir), references_before);
}

#[test]
fn unknown_header_identity_preserves_the_exact_freeze_error() {
    let identity = ExternalCallableId::from_raw(11);
    let mut facts = CheckedBackendCallables::default();
    let result = facts.freeze_declaration_identities([identity], |identity| {
        Err(DependencyFactError::UnknownCallable(identity))
    });
    assert_eq!(result, Err(DependencyFactError::UnknownCallable(identity)));
    assert!(facts.declaration_identity(identity).is_none());
    assert!(facts.klib_body_callables().is_empty());
}

fn sam_value(
    ir: &mut crate::ir::IrFile,
    method: u32,
    alias: u32,
    default: u32,
) -> crate::ir::ExprId {
    use crate::ir::{IrExpr, IrFunction, IrSamMethod, IrSamMethodFrame, IrSamTarget};
    use crate::types::Ty;
    let implementation = ir.add_fun(IrFunction {
        name: "samImplementation".into(),
        params: vec![],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![],
    });
    let frame = |id| IrSamMethodFrame {
        method: Some(IrSamMethod::External(ExternalCallableId::from_raw(id))),
        parameters: vec![],
        result: Ty::Unit,
        answers_function_invoke: false,
    };
    ir.add_expr(IrExpr::Lambda {
        impl_fn: implementation,
        arity: 0,
        captures: vec![],
        inline_body: None,
        sam: Some(Box::new(IrSamTarget {
            classifier: crate::types::type_name("sample/Action"),
            method: "run".into(),
            method_target: IrSamMethod::External(ExternalCallableId::from_raw(method)),
            parameters: vec![],
            result: Ty::Unit,
            declared_parameters: vec![],
            declared_result: Ty::Unit,
            interface_parameters: vec![],
            interface_result: Ty::Unit,
            contravariant_parameters: vec![],
            context_count: 0,
            has_receiver: false,
            suspend: false,
            source_suspend: false,
            requires_object_dispatch: false,
            class_realization: false,
            overridden_results: vec![],
            dispatch_methods: vec![frame(method), frame(alias)],
            default_methods: vec![frame(default)],
            function_adapter: false,
            wraps_function_value: false,
            nullable: false,
            kotlin_interface: true,
            parameter_identities: vec![],
            type_parameters: vec![],
            placement: crate::ir::IrSamPlacement::ThisFile,
        })),
    })
}

#[test]
fn only_emitted_sam_values_freeze_method_headers_and_they_are_not_body_calls() {
    use crate::ir::{IrFile, IrFunction};
    use crate::types::Ty;
    struct Missing;
    impl crate::symbol_source::SymbolSource for Missing {}
    let mut ir = IrFile::default();
    let orphan = sam_value(&mut ir, 7, 11, 19);
    let template = ir.add_fun(IrFunction {
        name: "cloningOnly".into(),
        params: vec![],
        ret: Ty::obj("sample/Action"),
        body: Some(orphan),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![],
    });
    ir.inline_only_fns.insert(template);
    let unused = references::referenced_dependencies(&ir);
    assert!(unused.sam_declarations.is_empty());
    assert!(unused.callables.is_empty());
    let facts = CheckedBackendCallables::freeze(&ir, &Missing).unwrap();
    assert!(facts
        .sam_declaration(ExternalCallableId::from_raw(7))
        .is_none());
    assert!(facts.klib_body_callables().is_empty());

    let live = sam_value(&mut ir, 31, 47, 63);
    ir.add_fun(IrFunction {
        name: "make".into(),
        params: vec![],
        ret: Ty::obj("sample/Action"),
        body: Some(live),
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![],
    });
    let emitted = references::referenced_dependencies(&ir);
    assert_eq!(
        emitted.sam_declarations,
        [31, 47, 63]
            .map(ExternalCallableId::from_raw)
            .into_iter()
            .collect()
    );
    assert!(emitted.callables.is_empty());
    assert!(matches!(CheckedBackendCallables::freeze(&ir, &Missing),
        Err(DependencyFactError::UnknownCallable(identity)) if identity == ExternalCallableId::from_raw(31)));
}

fn dependency_holder_default(
    identity: ExternalCallableId,
    name: &str,
    declaring_interface: TypeName,
    dispatch_interface: TypeName,
) -> crate::fir::ResolvedInheritedDefault {
    crate::fir::ResolvedInheritedDefault {
        name: crate::fir::InheritedMemberName::Function(name.into()),
        function: Some(crate::fir::ResolvedFunctionOverrideTarget::External(
            identity,
        )),
        accessor: None,
        annotation_origin: Some(crate::fir::InheritedDefaultAnnotationOrigin::Function(
            crate::fir::ResolvedFunctionOverrideTarget::External(identity),
        )),
        declaring_interface,
        first_superinterface: Some(dispatch_interface),
        dispatch_interface,
        parameters: Box::new([]),
        parameter_identities: Box::new([]),
        result: crate::types::Ty::Int,
        overridden_results: Box::default(),
        collection_barrier: None,
        applied_parameters: Box::new([]),
        applied_result: crate::types::Ty::Int,
        type_parameters: Box::default(),
        suspend: false,
        vararg: false,
        body: crate::fir::InheritedDefaultBody::DependencyHolder(identity),
    }
}

fn empty_source_class_members(
    inherited_defaults: Vec<crate::fir::ResolvedInheritedDefault>,
) -> crate::backend::source_class_members::SourceClassMembers {
    crate::backend::source_class_members::SourceClassMembers {
        superclass: None,
        superclass_chain: Box::default(),
        type_parameters: None,
        functions: Box::default(),
        properties: Box::default(),
        hierarchy: None,
        function_overrides: Box::default(),
        property_overrides: Box::default(),
        interface_delegations: Box::default(),
        inherited_defaults: inherited_defaults.into_boxed_slice(),
    }
}

fn external_holder_realization(
    owner: TypeName,
    name: &str,
    holder_owner: TypeName,
) -> crate::libraries::ExternalCallableRealization {
    let mut callable = crate::libraries::LibraryCallable::library(
        owner,
        name,
        Vec::new(),
        crate::types::Ty::Int,
        crate::types::Ty::Int,
        "()I",
    );
    callable.owner_is_interface = true;
    callable.nonvirtual_realization = Some(Box::new(crate::libraries::NonvirtualCallRealization {
        owner: holder_owner,
        descriptor: "()I".to_string(),
    }));
    crate::libraries::ExternalCallableRealization {
        callable,
        kind: crate::libraries::ExternalCallableKind::Member,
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
        klib_compiled_function_parameters: None,
        declares_parameter_defaults: false,
        default_parameters: Default::default(),
        composable_parameters: Default::default(),
        synthetic_parameters: Default::default(),
        target_scheme: None,
        companion_extension: false,
    }
}

#[test]
fn sibling_superclass_superinterface_and_value_class_freeze_holder_decisions() {
    use crate::libraries::LibraryType;
    use crate::types::{type_name, Ty};

    let direct_dep = type_name("dep/Direct");
    let base_dep = type_name("dep/Base");
    let sub_dep = type_name("dep/Sub");
    let mid_holder = type_name("dep/Sub$DefaultImpls");
    let direct_holder = type_name("dep/Direct$DefaultImpls");
    let base_holder = type_name("dep/Base$DefaultImpls");

    let direct_id = ExternalCallableId::from_raw(101);
    let republished_id = ExternalCallableId::from_raw(102);
    let iface_id = ExternalCallableId::from_raw(103);
    let value_class_id = ExternalCallableId::from_raw(104);

    let sibling_base = type_name("app/Base");
    let active_sub = type_name("app/Sub");
    let sibling_iface = type_name("app/SiblingIface");
    let active_iface = type_name("app/ActiveIface");
    let sibling_vc = type_name("app/SiblingBox");

    struct Provider {
        direct_dep: TypeName,
        base_dep: TypeName,
        sub_dep: TypeName,
        mid_holder: TypeName,
        direct_id: ExternalCallableId,
        republished_id: ExternalCallableId,
        iface_id: ExternalCallableId,
        value_class_id: ExternalCallableId,
        direct_holder: TypeName,
        base_holder: TypeName,
    }

    impl crate::symbol_source::SymbolSource for Provider {
        fn classifier(&self, classifier: TypeName) -> Option<std::sync::Arc<LibraryType>> {
            (classifier == self.direct_dep
                || classifier == self.base_dep
                || classifier == self.sub_dep)
                .then(|| {
                    let mut shape = LibraryType::declaration_header();
                    shape.kind = crate::libraries::TypeKind::Interface;
                    std::sync::Arc::new(shape)
                })
        }

        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization> {
            if identity == self.direct_id {
                Some(external_holder_realization(
                    self.direct_dep,
                    "direct",
                    self.direct_holder,
                ))
            } else if identity == self.republished_id {
                Some(external_holder_realization(
                    self.base_dep,
                    "repub",
                    self.base_holder,
                ))
            } else if identity == self.iface_id {
                Some(external_holder_realization(
                    self.direct_dep,
                    "ifaceFn",
                    self.direct_holder,
                ))
            } else if identity == self.value_class_id {
                Some(external_holder_realization(
                    self.direct_dep,
                    "vcFn",
                    self.direct_holder,
                ))
            } else {
                None
            }
        }

        fn republished_default_holder(
            &self,
            interface: TypeName,
            identity: ExternalCallableId,
        ) -> Option<crate::libraries::NonvirtualCallRealization> {
            (interface == self.sub_dep && identity == self.republished_id).then(|| {
                crate::libraries::NonvirtualCallRealization {
                    owner: self.mid_holder,
                    descriptor: "()I".to_string(),
                }
            })
        }
    }

    let provider = Provider {
        direct_dep,
        base_dep,
        sub_dep,
        mid_holder,
        direct_id,
        republished_id,
        iface_id,
        value_class_id,
        direct_holder,
        base_holder,
    };

    let mut sibling_vc_shape = LibraryType::declaration_header();
    sibling_vc_shape.value_underlying = Some(Ty::Int);
    let mut sibling_iface_shape = LibraryType::declaration_header();
    sibling_iface_shape.kind = crate::libraries::TypeKind::Interface;
    let mut active_iface_shape = LibraryType::declaration_header();
    active_iface_shape.kind = crate::libraries::TypeKind::Interface;
    active_iface_shape.supertypes = crate::types::TypeNameList::from(vec![sibling_iface]);
    let mut sibling_base_shape = LibraryType::declaration_header();
    sibling_base_shape.inheritance.is_extensible = true;

    let mut module = crate::backend::BackendModuleFacts::from_classifiers(
        [
            (sibling_base, sibling_base_shape),
            (sibling_iface, sibling_iface_shape),
            (active_iface, active_iface_shape),
            (sibling_vc, sibling_vc_shape),
        ],
        [],
    )
    .unwrap();
    module.publish_test_source_class_members(
        sibling_base,
        empty_source_class_members(vec![
            dependency_holder_default(direct_id, "direct", direct_dep, direct_dep),
            dependency_holder_default(republished_id, "repub", base_dep, sub_dep),
        ]),
    );
    module.publish_test_source_class_members(
        sibling_iface,
        empty_source_class_members(vec![dependency_holder_default(
            iface_id, "ifaceFn", direct_dep, direct_dep,
        )]),
    );
    module.publish_test_inherited_defaults(
        sibling_vc,
        vec![dependency_holder_default(
            value_class_id,
            "vcFn",
            direct_dep,
            direct_dep,
        )],
    );

    let classifiers = crate::backend::CheckedBackendClassifiers::new(&module, &provider);

    let mut ir = crate::ir::IrFile::default();
    let mut sub_class = crate::ir::IrClass::synthetic(active_sub);
    sub_class.superclass = sibling_base;
    ir.add_class(sub_class);
    ir.superclass_chains.insert(active_sub, vec![sibling_base]);

    let mut iface_class = crate::ir::IrClass::synthetic(active_iface);
    iface_class.is_interface = true;
    iface_class.interfaces = crate::types::TypeNameList::from(vec![sibling_iface]);
    ir.add_class(iface_class);

    ir.insert_external_value_class_name(sibling_vc, Ty::Int);

    let facts =
        CheckedBackendCallables::freeze_with_class_declarations(&ir, &provider, &classifiers)
            .unwrap();

    assert_eq!(
        facts.inherited_default_holder(direct_id, direct_dep),
        Some(&InheritedDefaultHolder::Declaring)
    );
    assert_eq!(
        facts.inherited_default_holder(republished_id, sub_dep),
        Some(&InheritedDefaultHolder::Republished(
            crate::libraries::NonvirtualCallRealization {
                owner: mid_holder,
                descriptor: "()I".to_string(),
            }
        ))
    );
    assert_eq!(
        facts.inherited_default_holder(iface_id, direct_dep),
        Some(&InheritedDefaultHolder::Declaring)
    );
    assert_eq!(
        facts.inherited_default_holder(value_class_id, direct_dep),
        Some(&InheritedDefaultHolder::Declaring)
    );

    for id in [direct_id, republished_id, iface_id, value_class_id] {
        assert!(facts.callable(id).is_none());
        assert!(facts.callable_declaration(id).is_some());
    }
    assert!(facts.klib_body_callables().is_empty());
    assert_eq!(facts.first_source_intermediate_default(), None);
}

#[test]
fn first_source_intermediate_default_ignores_sibling_classes() {
    use crate::libraries::LibraryType;
    use crate::types::type_name;

    let dep_iface = type_name("dep/Base");
    let source_intermediate = type_name("app/SourceIntermediate");
    let active_intermediate = type_name("app/ActiveIntermediate");
    let sibling_base = type_name("app/SiblingBase");
    let active_sub = type_name("app/ActiveSub");

    let sibling_default = ExternalCallableId::from_raw(201);
    let active_default = ExternalCallableId::from_raw(202);

    struct Provider {
        dep_iface: TypeName,
        sibling_default: ExternalCallableId,
        active_default: ExternalCallableId,
    }

    impl crate::symbol_source::SymbolSource for Provider {
        fn classifier(&self, classifier: TypeName) -> Option<std::sync::Arc<LibraryType>> {
            (classifier == self.dep_iface).then(|| {
                let mut shape = LibraryType::declaration_header();
                shape.kind = crate::libraries::TypeKind::Interface;
                std::sync::Arc::new(shape)
            })
        }

        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization> {
            (identity == self.sibling_default || identity == self.active_default).then(|| {
                external_holder_realization(self.dep_iface, "f", type_name("dep/Base$DefaultImpls"))
            })
        }
    }

    let provider = Provider {
        dep_iface,
        sibling_default,
        active_default,
    };
    let mut module = crate::backend::BackendModuleFacts::from_classifiers([], []).unwrap();
    module.publish_test_source_class_members(
        sibling_base,
        empty_source_class_members(vec![dependency_holder_default(
            sibling_default,
            "f",
            dep_iface,
            source_intermediate,
        )]),
    );
    let classifiers = crate::backend::CheckedBackendClassifiers::new(&module, &provider);

    let mut ir = crate::ir::IrFile::default();
    let mut sub_class = crate::ir::IrClass::synthetic(active_sub);
    sub_class.superclass = sibling_base;
    ir.add_class(sub_class);
    ir.superclass_chains.insert(active_sub, vec![sibling_base]);

    let facts =
        CheckedBackendCallables::freeze_with_class_declarations(&ir, &provider, &classifiers)
            .unwrap();
    assert_eq!(
        facts.inherited_default_holder(sibling_default, source_intermediate),
        Some(&InheritedDefaultHolder::SourceIntermediate)
    );
    assert_eq!(facts.first_source_intermediate_default(), None);

    ir.inherited_defaults.insert(
        active_sub,
        vec![dependency_holder_default(
            active_default,
            "f",
            dep_iface,
            active_intermediate,
        )],
    );
    let facts =
        CheckedBackendCallables::freeze_with_class_declarations(&ir, &provider, &classifiers)
            .unwrap();
    assert_eq!(
        facts.first_source_intermediate_default(),
        Some((active_default, active_intermediate))
    );
}
