//! Explicit declaration-name facts for hand-built emitter fixtures.

use super::*;
use krusty::libraries::ClassifierDeclarationKey;
use krusty::types::ClassifierDeclarationName;

pub(super) struct DeclarationNames<'a>(pub(super) &'a IrFile);

impl BackendClassifierSource for DeclarationNames<'_> {
    fn classifier(
        &self,
        _: krusty::types::TypeName,
    ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
        None
    }

    fn classifier_declaration_name(
        &self,
        declaration: ClassifierDeclarationKey,
    ) -> Option<Option<ClassifierDeclarationName>> {
        let ClassifierDeclarationKey::Ordinary(identity) = declaration else {
            return None;
        };
        self.0
            .class_id_by_name(identity)
            .map(|id| self.0.classes[id as usize].declaration_name.clone())
    }
}

#[test]
fn nested_metadata_uses_declaration_identity_not_generated_name_shape() {
    let mut ir = IrFile::default();
    let mut outer = krusty::plugins::synthetic_class("demo/Outer");
    outer.is_source_declared = true;
    outer.declaration_name = Some(ClassifierDeclarationName::TopLevel {
        package: krusty::types::type_name("demo"),
        name: "Outer".into(),
    });
    let outer_id = ir.add_class(outer);
    ir.record_class_source_order(outer_id, 0);

    // A digit is valid in a source identifier; the former generated-name heuristic dropped it.
    let mut declared = krusty::plugins::synthetic_class("demo/Outer$Node2");
    declared.is_source_declared = true;
    declared.declaration_name = Some(ClassifierDeclarationName::Nested {
        owner: krusty::types::type_name("demo/Outer"),
        name: "Node2".into(),
    });
    let declared_id = ir.add_class(declared);
    ir.record_class_source_order(declared_id, 1);

    // Looking nested is not sufficient: implementation classes are not metadata declarations.
    ir.add_class(krusty::plugins::synthetic_class("demo/Outer$Impl3"));
    krusty::metadata::class_declarations::record_all(&mut ir);

    let metadata = build_class_metadata_with_facts(
        &ir,
        &ir.classes[outer_id as usize],
        &EmitOptions::default(),
        super::class_metadata::ClassMetadataFacts {
            override_results: &crate::override_results::OverrideResults::default(),
            locals: &LocalDelegatedProperties::default(),
            signature_symbols: &DeclarationNames(&ir),
            run: &EmitRun::default(),
            nested_classifiers:
                &krusty::metadata::class_declarations::NestedClassifierInventory::new(&ir),
        },
    )
    .expect("plain source class metadata");
    assert!(metadata.d2.iter().any(|entry| entry == "Node2"));
    assert!(!metadata.d2.iter().any(|entry| entry == "Impl3"));
}

#[test]
fn primary_constructor_and_property_metadata_map_unit_to_object() {
    let mut ir = IrFile::default();
    let mut class = krusty::plugins::synthetic_class("demo/Box");
    class.is_source_declared = true;
    class.declaration_name = Some(ClassifierDeclarationName::TopLevel {
        package: krusty::types::type_name("demo"),
        name: "Box".into(),
    });
    class.ctor_args = vec![krusty::ir::IrCtorArg {
        name: Some("x".into()),
        context_kind: krusty::types::ContextParameterKind::None,
        ty: Ty::Unit,
        declared_ty: Some(Ty::Unit),
        is_field: true,
        field_index: Some(0),
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: None,
        provenance: krusty::ir::IrCtorParameterProvenance::Value,
        capture_identity: None,
    }];
    class.ctor_param_count = 1;
    class
        .fields
        .push(krusty::ir::IrField::new("x".into(), Ty::Unit));
    class.properties.push(krusty::ir::IrProperty {
        name: "x".into(),
        origin: krusty::ir::IrPropertyOrigin::Declaration,
        declaration_span: None,
        diagnostic_span: None,
        getter_diagnostic_span: None,
        setter_diagnostic_span: None,
        context_params: Vec::new(),
        source_order: 0,
        decl_line: 0,
        accessor_lines: krusty::ir::IrAccessorLines::default(),
        ty: Ty::Unit,
        type_params: Vec::new(),
        visibility: krusty::types::Visibility::Public,
        return_value_status: Default::default(),
        annotations: Box::new([]),
        initializer: None,
        has_constant_initializer: false,
        storage_ty: None,
        backing_field: Some(0),
        is_var: true,
        is_open: false,
        dispatched: false,
        modifiers: Default::default(),
        delegate_field: None,
        is_private: false,
        setter_visibility: krusty::types::Visibility::Public,
        getter: None,
        setter: None,
        needs_access_bridge: false,
        accessor_annotations: Default::default(),
    });
    let class_id = ir.add_class(class);
    ir.record_class_source_order(class_id, 0);
    krusty::metadata::class_declarations::record_all(&mut ir);

    let metadata = build_class_metadata_with_facts(
        &ir,
        &ir.classes[class_id as usize],
        &EmitOptions::default(),
        super::class_metadata::ClassMetadataFacts {
            override_results: &crate::override_results::OverrideResults::default(),
            locals: &LocalDelegatedProperties::default(),
            signature_symbols: &DeclarationNames(&ir),
            run: &EmitRun::default(),
            nested_classifiers:
                &krusty::metadata::class_declarations::NestedClassifierInventory::new(&ir),
        },
    )
    .expect("plain source class metadata");
    assert!(metadata.d2.iter().any(|entry| entry == "(Lkotlin/Unit;)V"));
    assert!(!metadata.d2.iter().any(|entry| entry == "(V)V"));
}
