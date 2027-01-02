use super::*;
use crate::fir::DeclarationId;
use crate::ir::{IrCapturedReceiver, IrConstructorCapture, IrCtorArg, IrField, IrFunction};
use crate::types::Ty;

// These owning transformation fixtures supply closed ownership explicitly. The whole-source
// tests below exercise the actual compiler authority and declaration/source derivation.
fn retire_fixture(ir: &mut IrFile) {
    retire(
        ir,
        &crate::plugins::registry::NativePlugins::none(),
        &HashSet::from_iter([0]),
    )
}

fn captured_class() -> IrFile {
    let mut ir = IrFile::default();
    let mut class = crate::ir::test_support::blank_class("p/Local");
    class.is_source_declared = true;
    class.is_local_class = true;
    class.fields = vec![IrField::new("receiver".into(), Ty::obj("p/Outer")).with_is_final(true)];
    class.ctor_args.push(IrCtorArg {
        name: None,
        context_kind: crate::types::ContextParameterKind::None,
        ty: Ty::obj("p/Outer"),
        declared_ty: None,
        is_field: true,
        field_index: Some(0),
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: Some(IrConstructorCapture {
            source_name: "receiver".into(),
            receiver: Some(IrCapturedReceiver::Enclosing {
                classifier: "p/Outer".into(),
                owner: Some(DeclarationId::from_raw(2)),
            }),
            crossinline_parameter: None,
            inlined: false,
            shared_cell: false,
        }),
        provenance: IrCtorParameterProvenance::Capture,
        capture_identity: Some(ClassCaptureIdentity::EnclosingClass("p/Outer".into())),
    });
    class.constructor_prefix_count = 1;
    class.ctor_param_count = 1;
    class.pre_super_param_fields.push((0, 0));
    ir.classes.push(class);
    ir.classes
        .push(crate::ir::test_support::blank_class("p/Outer"));
    ir.checked_classifier_classes
        .insert(DeclarationId::from_raw(1), 0);
    ir.checked_classifier_classes
        .insert(DeclarationId::from_raw(2), 1);
    ir.class_capture_identities.insert(
        (0, 0),
        ClassCaptureIdentity::EnclosingClass("p/Outer".into()),
    );
    ir.class_capture_order.insert(0, vec![0].into_boxed_slice());
    ir
}

#[test]
fn an_unread_field_retires_without_changing_constructor_transport() {
    let mut ir = captured_class();
    let operand = ir.add_expr(IrExpr::GetValue(1));
    let effect = ir.add_expr(IrExpr::SetValue {
        var: 8,
        value: operand,
    });
    ir.classes[0].super_args.push(effect);
    let identities = ir.class_capture_identities.clone();
    let order = ir.class_capture_order.clone();
    retire_fixture(&mut ir);
    let class = &ir.classes[0];
    assert!(class.fields.is_empty());
    assert_eq!(class.ctor_param_count, 0);
    assert_eq!(class.constructor_prefix_count, 1);
    assert_eq!(class.ctor_args.len(), 1);
    assert_eq!(class.ctor_args[0].ty, Ty::obj("p/Outer"));
    assert!(!class.ctor_args[0].is_field);
    assert_eq!(class.ctor_args[0].field_index, None);
    assert_eq!(class.pre_super_param_fields, []);
    assert_eq!(class.super_args, [effect]);
    assert!(matches!(ir.expr(effect), IrExpr::SetValue { var: 8, value } if *value == operand));
    assert_eq!(ir.class_capture_identities, identities);
    assert_eq!(ir.class_capture_order, order);
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].constructor_prefix_count, 1);
}

#[test]
fn a_read_in_another_class_or_unattached_template_keeps_storage() {
    for kind in 0..3 {
        let mut ir = captured_class();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(match kind {
            0 => IrExpr::GetField {
                receiver,
                class: 0,
                index: 0,
            },
            1 => IrExpr::LateinitInitialized {
                receiver,
                class: 0,
                index: 0,
            },
            _ => IrExpr::SetField {
                receiver,
                class: 0,
                index: 0,
                value: receiver,
            },
        });
        // An unattached expression is intentional: templates/defaults are not emitted roots yet.
        if kind == 0 {
            ir.functions.push(IrFunction {
                name: "read".into(),
                params: Vec::new(),
                ret: Ty::obj("p/Outer"),
                body: Some(read),
                is_static: false,
                dispatch_receiver: Some("p/Outer".into()),
                param_checks: Vec::new(),
            });
            ir.classes[1].methods.push(0);
        }
        retire_fixture(&mut ir);
        assert_eq!(ir.classes[0].fields.len(), 1);
        assert_eq!(ir.classes[0].ctor_args[0].field_index, Some(0));
    }
}

#[test]
fn a_semantic_enclosing_edge_keeps_its_implicit_storage() {
    let mut ir = captured_class();
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.add_expr(IrExpr::EnclosingInstance {
        receiver,
        inner: "p/Local".into(),
        outer: "p/Outer".into(),
    });
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
}

#[test]
fn physical_compaction_preserves_other_fields_and_their_side_effects() {
    let mut ir = captured_class();
    ir.classes[0]
        .fields
        .push(IrField::new("declared".into(), Ty::Int));
    ir.classes[0]
        .properties
        .push(crate::ir::IrProperty::stored_value(
            "declared".into(),
            Ty::Int,
            1,
        ));
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let value = ir.add_expr(IrExpr::SetValue {
        var: 7,
        value: receiver,
    });
    let write = ir.add_expr(IrExpr::SetField {
        receiver,
        class: 0,
        index: 1,
        value,
    });
    let read = ir.add_expr(IrExpr::GetField {
        receiver,
        class: 0,
        index: 1,
    });
    ir.classes[0].init_body = Some(write);
    ir.shared_class_capture_fields.insert((0, 1), Ty::Int);
    ir.classes[0].properties[0].delegate_field = Some(1);
    let owner = ir.classes[0].fq_name;
    ir.member_ext_props.insert(
        owner,
        vec![crate::ir::MemberExtProp {
            name: "extension".into(),
            declaration_span: None,
            diagnostic_span: None,
            getter_diagnostic_span: None,
            setter_diagnostic_span: None,
            source_order: 0,
            receiver: Ty::String,
            ty: Ty::Int,
            context_params: Vec::new(),
            is_var: false,
            is_abstract: false,
            modifiers: Default::default(),
            delegate_field: Some(1),
            getter: 0,
            setter: None,
            visibility: crate::types::Visibility::Private,
            setter_visibility: crate::types::Visibility::Private,
            type_params: Vec::new(),
            return_value_status: Default::default(),
            accessor_annotations: Default::default(),
        }],
    );
    let property = crate::fir::PropertyId::from_raw(0);
    ir.local_property_layouts.insert(
        property,
        IrLocalPropertyLayout::Member {
            class: 0,
            owner,
            backing_field: Some(1),
            getter: None,
            setter: None,
            interface: false,
            name: "declared".into(),
            ty: Ty::Int,
            mutable: false,
            private: true,
            context_parameters: Vec::new(),
            property: 0,
        },
    );
    ir.checked_interface_delegation_fields
        .insert((DeclarationId::from_raw(1), 0), 1);
    let mut declared = ir.classes[0].ctor_args[0].clone();
    declared.provenance = IrCtorParameterProvenance::Value;
    declared.ty = Ty::Int;
    declared.capture = None;
    declared.capture_identity = None;
    declared.field_index = Some(1);
    ir.classes[0].ctor_args.push(declared);
    ir.classes[0].pre_super_param_fields.push((1, 1));
    ir.classes[0].ctor_param_count = 2;
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.classes[0].properties[0].backing_field, Some(0));
    assert_eq!(ir.shared_class_capture_fields.get(&(0, 0)), Some(&Ty::Int));
    assert_eq!(ir.classes[0].properties[0].delegate_field, Some(0));
    assert_eq!(ir.member_ext_props[&owner][0].delegate_field, Some(0));
    assert!(matches!(
        ir.local_property_layouts[&property],
        IrLocalPropertyLayout::Member {
            backing_field: Some(0),
            ..
        }
    ));
    assert_eq!(
        ir.checked_interface_delegation_fields[&(DeclarationId::from_raw(1), 0)],
        0
    );
    assert_eq!(ir.classes[0].ctor_args[1].field_index, Some(0));
    assert_eq!(ir.classes[0].pre_super_param_fields, [(1, 0)]);
    assert_eq!(ir.classes[0].ctor_param_count, 1);
    assert_eq!(ir.classes[0].init_body, Some(write));
    assert!(
        matches!(ir.expr(write), IrExpr::SetField { index: 0, value: actual, .. } if *actual == value)
    );
    assert!(matches!(ir.expr(read), IrExpr::GetField { index: 0, .. }));
    assert!(matches!(ir.expr(value), IrExpr::SetValue { var: 7, .. }));
}

#[test]
fn unknown_coordinates_keep_the_changed_owner_unchanged() {
    let mut ir = captured_class();
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.add_expr(IrExpr::GetField {
        receiver,
        class: 0,
        index: 9,
    });
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.classes[0].ctor_args[0].field_index, Some(0));
    assert_eq!(ir.classes[0].pre_super_param_fields, [(0, 0)]);
}

#[test]
fn an_unrelated_orphan_coordinate_is_not_revalidated_or_changed() {
    let mut ir = captured_class();
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let orphan = ir.add_expr(IrExpr::GetField {
        receiver,
        class: 1,
        index: 9,
    });
    retire_fixture(&mut ir);
    assert!(ir.classes[0].fields.is_empty());
    assert_eq!(ir.classes[0].constructor_prefix_count, 1);
    assert!(matches!(
        ir.expr(orphan),
        IrExpr::GetField {
            class: 1,
            index: 9,
            ..
        }
    ));
}

#[test]
fn incomplete_owner_proof_does_not_prevent_an_independent_owner_retiring() {
    let mut ir = captured_class();
    let mut independent = ir.classes[0].clone();
    independent.fq_name = "p/Independent".into();
    ir.classes.push(independent);
    ir.checked_classifier_classes
        .insert(DeclarationId::from_raw(3), 2);
    ir.class_capture_identities.insert(
        (2, 0),
        ClassCaptureIdentity::EnclosingClass("p/Outer".into()),
    );
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.add_expr(IrExpr::GetField {
        receiver,
        class: 0,
        index: 9,
    });
    retire(
        &mut ir,
        &crate::plugins::registry::NativePlugins::none(),
        &HashSet::from_iter([0, 2]),
    );
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.classes[0].ctor_args[0].field_index, Some(0));
    assert!(ir.classes[2].fields.is_empty());
    assert_eq!(ir.classes[2].constructor_prefix_count, 1);
    assert_eq!(
        ir.class_capture_identities[&(2, 0)],
        ClassCaptureIdentity::EnclosingClass("p/Outer".into())
    );
}

#[test]
fn unpartitionable_delegate_owner_and_opaque_signatures_keep_storage() {
    let mut ir = captured_class();
    ir.checked_interface_delegation_fields
        .insert((DeclarationId::from_raw(99), 0), 0);
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(
        ir.checked_interface_delegation_fields[&(DeclarationId::from_raw(99), 0)],
        0
    );

    let mut ir = captured_class();
    let signatures = vec![("declared".to_string(), "Lp/Outer;".to_string())];
    ir.insert_field_signatures("p/Local", signatures.clone());
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.field_signatures("p/Local"), Some(&signatures));
}

#[test]
fn legacy_implicit_field_mapping_keeps_the_entire_owner_layout() {
    let mut ir = captured_class();
    let mut implicit = ir.classes[0].ctor_args[0].clone();
    implicit.field_index = None;
    ir.classes[0].ctor_args.push(implicit);
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.classes[0].ctor_args[0].field_index, Some(0));
    assert_eq!(ir.classes[0].ctor_args[1].field_index, None);
}

#[test]
fn receiver_owner_must_be_the_exact_declared_classifier() {
    for kind in 0..2 {
        let mut ir = captured_class();
        let capture = ir.classes[0].ctor_args[0].capture.as_mut().unwrap();
        let Some(IrCapturedReceiver::Enclosing { owner, .. }) = capture.receiver.as_mut() else {
            unreachable!()
        };
        match kind {
            0 => *owner = None,
            _ => *owner = Some(DeclarationId::from_raw(1)),
        }
        retire_fixture(&mut ir);
        assert_eq!(ir.classes[0].fields.len(), 1);
    }
}

#[test]
fn deferred_plugin_and_opaque_consumers_keep_storage() {
    let mut ir = captured_class();
    let plugins =
        crate::plugins::registry::PluginRegistry::with_builtins().every_native_extension();
    assert!(!plugins.is_empty());
    retire(&mut ir, &plugins, &HashSet::from_iter([0]));
    assert_eq!(ir.classes[0].fields.len(), 1);
    ir.add_expr(IrExpr::PluginPlaceholder {
        plugin: "fixture",
        kind: "deferred",
        exprs: Vec::new(),
        data: Vec::new(),
        types: Vec::new(),
    });
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
}

#[test]
fn atomic_field_operations_keep_used_storage_and_remap_compacted_indices() {
    for kind in 0..2 {
        let mut ir = captured_class();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let delta = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(1)));
        ir.add_expr(IrExpr::Checked(Box::new(if kind == 0 {
            crate::ir::IrCheckedOperation::AtomicField {
                operation: crate::libraries::AtomicOperation::FetchAndAdd,
                storage: crate::ir::IrAtomicFieldStorage::Instance {
                    receiver,
                    class: 0,
                    index: 0,
                },
                operands: vec![delta],
            }
        } else {
            crate::ir::IrCheckedOperation::FieldDesignation {
                receiver,
                class: 0,
                index: 0,
                ty: Ty::Int,
                final_: false,
            }
        })));
        retire_fixture(&mut ir);
        assert_eq!(ir.classes[0].fields.len(), 1);
        assert_eq!(ir.classes[0].ctor_args[0].field_index, Some(0));
    }

    let mut ir = captured_class();
    ir.classes[0]
        .fields
        .push(IrField::new("atomic".into(), Ty::Int));
    let mut declared = ir.classes[0].ctor_args[0].clone();
    declared.provenance = IrCtorParameterProvenance::Value;
    declared.ty = Ty::Int;
    declared.capture = None;
    declared.capture_identity = None;
    declared.field_index = Some(1);
    ir.classes[0].ctor_args.push(declared);
    ir.classes[0].pre_super_param_fields.push((1, 1));
    ir.classes[0].ctor_param_count = 2;
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let delta = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(1)));
    let atomic = ir.add_expr(IrExpr::Checked(Box::new(
        crate::ir::IrCheckedOperation::AtomicField {
            operation: crate::libraries::AtomicOperation::FetchAndAdd,
            storage: crate::ir::IrAtomicFieldStorage::Instance {
                receiver,
                class: 0,
                index: 1,
            },
            operands: vec![delta],
        },
    )));
    let designation = ir.add_expr(IrExpr::Checked(Box::new(
        crate::ir::IrCheckedOperation::FieldDesignation {
            receiver,
            class: 0,
            index: 1,
            ty: Ty::Int,
            final_: false,
        },
    )));
    retire_fixture(&mut ir);
    assert_eq!(ir.classes[0].fields.len(), 1);
    assert_eq!(ir.classes[0].fields[0].name, "atomic");
    assert!(matches!(
        ir.expr(atomic),
        IrExpr::Checked(op)
            if matches!(
                op.as_ref(),
                crate::ir::IrCheckedOperation::AtomicField {
                    storage: crate::ir::IrAtomicFieldStorage::Instance { class: 0, index: 0, .. },
                    ..
                }
            )
    ));
    assert!(matches!(
        ir.expr(designation),
        IrExpr::Checked(op)
            if matches!(
                op.as_ref(),
                crate::ir::IrCheckedOperation::FieldDesignation {
                    class: 0,
                    index: 0,
                    ..
                }
            )
    ));
}

#[test]
fn missing_closed_source_authority_and_synthetic_roles_keep_storage() {
    let mut ir = captured_class();
    retire(
        &mut ir,
        &crate::plugins::registry::NativePlugins::none(),
        &HashSet::default(),
    );
    assert_eq!(ir.classes[0].fields.len(), 1);
    for role in 0..3 {
        let mut ir = captured_class();
        match role {
            0 => ir.classes[0].is_script = true,
            1 => ir.classes[0].is_compiler_generated = true,
            _ => ir.classes[0].is_source_declared = false,
        }
        retire_fixture(&mut ir);
        assert_eq!(ir.classes[0].fields.len(), 1);
    }
}

#[test]
fn specialized_copy_and_source_snapshots_keep_their_storage() {
    for (copy, source) in [(0, 2), (2, 0)] {
        let mut ir = captured_class();
        let mut copied = ir.classes[0].clone();
        copied.fq_name = "p/Copy".into();
        ir.classes.push(copied);
        let snapshot = crate::ir::IrSpecializedAnonymousClass {
            source,
            order: 0,
            caller_declaration: DeclarationId::from_raw(1),
            caller: None,
            caller_is_default: false,
            caller_source_name: "caller".into(),
            inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(0)),
            inline_callee_source_name: "callee".into(),
            inline_callee_default_entry: false,
            crossinline_operands: Vec::new(),
            parent: None,
            method_clones: Default::default(),
            bindings: Default::default(),
            reified_bindings: Default::default(),
            field_count: 1,
            property_count: 0,
            omitted_capture_fields: 0,
            constructor_parameters: vec![Some(0)],
            caller_property_uses: Vec::new(),
            pending_property_roots: Vec::new(),
        };
        ir.specialized_anonymous_classes
            .insert(copy, snapshot.clone());
        retire_fixture(&mut ir);
        assert_eq!(ir.classes[0].fields.len(), 1);
        assert_eq!(ir.specialized_anonymous_classes[&copy], snapshot);
    }
}

#[derive(Default)]
struct RecordedSource(std::sync::Mutex<Vec<IrFile>>);

impl crate::backend::Backend for RecordedSource {
    type State = ();

    fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
        crate::compilation_target::CompilationTarget::Jvm
    }

    fn lower_ir_file(
        &self,
        file: crate::backend::CheckedIrFile<'_>,
        _: &mut (),
        _: &mut crate::diag::DiagSink,
    ) -> Vec<crate::backend::Artifact> {
        if matches!(file.kind, crate::backend::CheckedIrUnitKind::Source) {
            self.0.lock().unwrap().push(file.ir);
        }
        Vec::new()
    }

    fn finalize(&self, _: (), _: &str) -> Vec<crate::backend::Artifact> {
        Vec::new()
    }
}

fn completed_source(source: &str) -> IrFile {
    completed_source_with_features(source, &[])
}

fn completed_source_with_features(source: &str, extra_features: &[&str]) -> IrFile {
    let mut paths = crate::toolchain::classpath_jars_for("// WITH_STDLIB");
    if let Some(jdk) = crate::toolchain::jdk_modules() {
        paths.push(jdk);
    }
    let libraries = crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(paths),
    ))
    .expect("JVM declaration provider");
    let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("CaptureStorage")];
    let stems = ["CaptureStorage".to_owned()];
    let mut features = crate::features::LangFeatures::default();
    for feature in extra_features {
        features.enable(feature);
    }
    let session =
        crate::features::Session::new(features, crate::features::Session::DEFAULT_MODULE_NAME);
    let mut diagnostics = crate::diag::DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(libraries)),
        &session,
        |files, symbols| crate::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diagnostics,
    );
    let backend = RecordedSource::default();
    crate::compiler::emit_analyzed(analysis, &stems, &backend, &mut diagnostics);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let mut files = backend.0.into_inner().unwrap();
    assert_eq!(files.len(), 1);
    files.remove(0)
}

#[test]
fn whole_constructor_lambda_has_no_field_and_keeps_the_exact_receiver_operand() {
    // The upstream corpus runs this shape on every backend (closures/captureInSuperConstructorCall/
    // kt4174.kt). Here the real compiler stream additionally checks the completed common-IR
    // storage/transport contract.
    let ir = completed_source(include_str!(
        "../../fir/body_check/local_class_tests/fixtures/localSuperclassOuterCapture.kt"
    ));
    let locals = ir
        .classes
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_source_declared && c.is_local_class)
        .collect::<Vec<_>>();
    let [(id, class)] = locals.as_slice() else {
        panic!("one declared local class")
    };
    assert!(class.fields.is_empty());
    assert_eq!(class.ctor_param_count, 0);
    assert_eq!(class.constructor_prefix_count, 1);
    assert_eq!(class.ctor_args.len(), 1);
    let argument = &class.ctor_args[0];
    assert!(!argument.is_field);
    assert_eq!(argument.field_index, None);
    assert_eq!(argument.provenance, IrCtorParameterProvenance::Capture);
    assert_eq!(class.pre_super_param_fields, []);
    let Some(ClassCaptureIdentity::EnclosingClass(owner)) = argument.capture_identity else {
        panic!("declared enclosing receiver")
    };
    assert_eq!(argument.ty, Ty::obj_name(owner));
    assert_eq!(
        ir.class_capture_identities.get(&(*id as u32, 0)),
        Some(&ClassCaptureIdentity::EnclosingClass(owner))
    );
    let mut pending = class
        .super_arg_prelude
        .iter()
        .chain(&class.super_args)
        .copied()
        .collect::<Vec<_>>();
    let mut seen = HashSet::default();
    let mut captures = Vec::new();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Lambda {
            impl_fn,
            captures: operands,
            ..
        } = ir.expr(expression)
        {
            captures.push((impl_fn, operands));
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    let [(function, operands)] = captures.as_slice() else {
        panic!("one superclass lambda")
    };
    assert_eq!(operands.len(), 1);
    assert!(matches!(ir.expr(operands[0]), IrExpr::GetValue(1)));
    let declaration = ir
        .checked_classifier_classes
        .iter()
        .find_map(|(&declaration, &class)| (class == *id as u32).then_some(declaration))
        .expect("selected original source classifier");
    let [identity] = ir.function_parameter_identities(**function).unwrap() else {
        panic!("one exact receiver capture parameter")
    };
    let crate::ir::IrParameterRole::CapturedValue { capture, .. } = identity.role else {
        panic!("constructor operand remains a captured value")
    };
    assert_eq!(
        capture.declaration,
        crate::ir::IrCapturedDeclaration::ConstructorReceiver {
            owner: declaration,
            parameter: 0,
        }
    );
}

#[test]
fn whole_later_member_and_inner_class_reads_keep_their_storage() {
    let member = completed_source(include_str!("fixtures/enclosingReceiverMemberStorage.kt"));
    let locals = member
        .classes
        .iter()
        .filter(|c| c.is_local_class)
        .collect::<Vec<_>>();
    assert_eq!(locals.len(), 1);
    assert_eq!(locals[0].fields.len(), 2);
    assert_eq!(locals[0].constructor_prefix_count, 2);
    assert_eq!(
        locals[0]
            .ctor_args
            .iter()
            .map(|a| (a.is_field, a.field_index))
            .collect::<Vec<_>>(),
        [(true, Some(0)), (true, Some(1))]
    );
    let nested = completed_source(include_str!("fixtures/enclosingReceiverNestedStorage.kt"));
    let locals = nested
        .classes
        .iter()
        .filter(|c| c.is_local_class && !c.is_inner_class)
        .collect::<Vec<_>>();
    assert_eq!(locals.len(), 1);
    assert_eq!(locals[0].fields.len(), 1);
    assert_eq!(locals[0].ctor_args[0].field_index, Some(0));
    let inners = nested
        .classes
        .iter()
        .filter(|c| c.is_inner_class)
        .collect::<Vec<_>>();
    assert_eq!(inners.len(), 1);
    assert_eq!(inners[0].fields.len(), 1);
    assert_eq!(inners[0].ctor_args[0].field_index, Some(0));
}

#[test]
fn direct_init_write_and_super_delegation_use_fieldless_shared_cell_prefix_parameters() {
    let direct_init = completed_source(
        "fun run(): Int {\n\
             var count = 0\n\
             object {\n\
                 init {\n\
                     count = 1\n\
                     count++\n\
                 }\n\
             }\n\
             return count\n\
         }\n",
    );
    let anon = direct_init
        .classes
        .iter()
        .find(|class| class.is_anonymous_object)
        .expect("anonymous object");
    assert!(anon.fields.is_empty());
    assert_eq!(anon.constructor_prefix_count, 1);
    assert_eq!(anon.ctor_args[0].field_index, None);
    assert!(anon.ctor_args[0]
        .capture
        .as_ref()
        .is_some_and(|capture| capture.shared_cell));

    let super_forward = completed_source(
        "fun run(): Int {\n\
             var count = 0\n\
             open class Base {\n\
                 val start = count++\n\
             }\n\
             class Derived : Base()\n\
             return Derived().start + count\n\
         }\n",
    );
    let base = super_forward
        .classes
        .iter()
        .find(|class| class.is_local_class && !class.has_non_top_superclass())
        .expect("Base local class");
    assert_eq!(base.constructor_prefix_count, 1);
    assert_eq!(base.ctor_args[0].field_index, None);
    assert!(base.ctor_args[0]
        .capture
        .as_ref()
        .is_some_and(|capture| capture.shared_cell));
    let derived_id = super_forward
        .classes
        .iter()
        .position(|class| class.is_local_class && class.superclass == base.fq_name)
        .expect("Derived local class") as u32;
    assert_eq!(
        super_forward
            .shared_super_capture_parameters
            .get(&(derived_id, 0)),
        Some(&Ty::Int)
    );
}

#[test]
fn constructor_prefix_lambda_forwarding_shared_capture_retains_shared_parameter_contract() {
    let ir = completed_source(
        "class Box(val fn: () -> Int)\n\
         fun run(): Int {\n\
             var count = 0\n\
             class Inner {\n\
                 fun bump(): Int {\n\
                     count++\n\
                     return count\n\
                 }\n\
             }\n\
             val outer = object {\n\
                 val box: Box\n\
                 init {\n\
                     box = Box {\n\
                         Inner().bump()\n\
                     }\n\
                 }\n\
                 fun outerBump() {\n\
                     count++\n\
                 }\n\
             }\n\
             outer.outerBump()\n\
             return outer.box.fn()\n\
         }\n",
    );
    let outer = ir
        .classes
        .iter()
        .find(|class| class.is_anonymous_object)
        .expect("outer anonymous object");
    let init_body = outer.init_body.expect("outer init_body");
    let mut pending = vec![init_body];
    let mut seen = HashSet::default();
    let mut prefix_lambdas = Vec::new();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Lambda {
            impl_fn, captures, ..
        } = ir.expr(expression)
        {
            prefix_lambdas.push((*impl_fn, captures.clone()));
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    let [(impl_fn, captures)] = prefix_lambdas.as_slice() else {
        panic!("expected one constructor-prefix lambda, found {prefix_lambdas:?}");
    };
    assert_eq!(captures.len(), 1);
    assert!(matches!(ir.expr(captures[0]), IrExpr::GetValue(_)));
    assert_eq!(
        ir.shared_capture_parameters.get(&(*impl_fn, 0)),
        Some(&Ty::Int),
        "forwarding a shared-cell prefix capture through class_storage_holder_read_kind must keep FirCapture.shared_cell"
    );
    let inner = ir
        .classes
        .iter()
        .find(|class| class.is_local_class && !class.is_anonymous_object)
        .expect("Inner local class");
    let inner_fq = inner.fq_name_id();
    let lambda_body = ir.functions[*impl_fn as usize]
        .body
        .expect("lifted prefix lambda body");
    let mut inner_constructions = Vec::new();
    let mut lambda_pending = vec![lambda_body];
    let mut lambda_seen = HashSet::default();
    while let Some(expression) = lambda_pending.pop() {
        if !lambda_seen.insert(expression) {
            continue;
        }
        if let IrExpr::New { internal, args, .. } = ir.expr(expression) {
            if *internal == inner_fq {
                inner_constructions.push(args.clone());
            }
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
            lambda_pending.push(child)
        });
    }
    let [inner_args] = inner_constructions.as_slice() else {
        panic!("expected one Inner construction inside prefix lambda");
    };
    assert!(
        inner_args
            .iter()
            .any(|&arg| matches!(ir.expr(arg), IrExpr::GetValue(_))),
        "Inner must receive the undereferenced shared-cell holder parameter: {inner_args:?}"
    );
}

#[test]
fn anonymous_object_and_local_subclass_retire_unread_capture_storage_while_inner_keeps_this0() {
    let anon = completed_source(
        "interface T { fun result(): String }\n\
         class A(val x: String) {\n\
             fun getx() = x\n\
             fun foo() = object : T {\n\
                 val bar = getx()\n\
                 override fun result() = bar\n\
             }\n\
         }\n",
    );
    let obj = anon
        .classes
        .iter()
        .find(|c| c.is_anonymous_object)
        .expect("anonymous object");
    assert_eq!(
        obj.fields
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["bar"]
    );
    assert_eq!(obj.constructor_prefix_count, 1);
    assert!(!obj.ctor_args[0].is_field);
    assert_eq!(obj.ctor_args[0].field_index, None);

    let local_val_and_var = completed_source(
        "open class Base(val s: String)\n\
         class Outer {\n\
             inner class Inner\n\
             fun foo(): String {\n\
                 val z = \"O\"\n\
                 var w = \"K\"\n\
                 class SubVal : Base(z)\n\
                 class SubVar : Base(w)\n\
                 val inner = Inner()\n\
                 return SubVal().s + SubVar().s + inner.toString()\n\
             }\n\
         }\n",
    );
    fn local_named<'a>(ir: &'a IrFile, name: &str) -> &'a crate::ir::IrClass {
        ir.classes
            .iter()
            .enumerate()
            .find(|(id, _)| {
                ir.local_class_name_provenance
                    .get(&(*id as ClassId))
                    .and_then(|p| p.segments.last())
                    .map(String::as_str)
                    == Some(name)
            })
            .map(|(_, c)| c)
            .unwrap_or_else(|| panic!("missing local class {name}"))
    }
    let sub_val = local_named(&local_val_and_var, "SubVal");
    assert!(sub_val.fields.is_empty());
    assert_eq!(sub_val.ctor_param_count, 0);
    assert_eq!(sub_val.constructor_prefix_count, 1);
    assert!(!sub_val.ctor_args[0].is_field);
    let sub_var = local_named(&local_val_and_var, "SubVar");
    // kotlinc keeps a shared `var` that only the super constructor call reads in the constructor's
    // `Ref$ObjectRef` parameter alone: `SubVar(Ref$ObjectRef<String>)` declares no field.
    assert!(sub_var.fields.is_empty());
    assert_eq!(sub_var.constructor_prefix_count, 1);
    assert_eq!(sub_var.ctor_args[0].field_index, None);
    assert!(sub_var.ctor_args[0]
        .capture
        .as_ref()
        .is_some_and(|capture| capture.shared_cell));
    let inner = local_val_and_var
        .classes
        .iter()
        .find(|c| c.is_inner_class)
        .expect("Inner");
    assert_eq!(inner.fields.len(), 1);
    assert_eq!(inner.ctor_args[0].field_index, Some(0));

    let nested_anon = completed_source(
        "interface T { fun result(): String }\n\
         class A(val x: String) {\n\
             fun getx() = x\n\
             fun foo() = object : T {\n\
                 val bar = object : T {\n\
                     val y = getx()\n\
                     override fun result() = y\n\
                 }\n\
                 override fun result() = bar.result()\n\
             }\n\
         }\n",
    );
    let nested_objs = nested_anon
        .classes
        .iter()
        .filter(|c| c.is_anonymous_object)
        .collect::<Vec<_>>();
    assert_eq!(nested_objs.len(), 2);
    for obj in nested_objs {
        assert!(
            !obj.fields.iter().any(|f| f.name == "this$0"),
            "{} unexpectedly kept this$0: {:?}",
            obj.fq_name(),
            obj.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
        );
    }

    let write_in_init = completed_source(
        "class Outer {\n\
             fun foo(): String {\n\
                 var w = \"NO\"\n\
                 class WriteInit {\n\
                     init { w = \"OK\" }\n\
                 }\n\
                 WriteInit()\n\
                 return w\n\
             }\n\
         }\n",
    );
    let write_init_cls = local_named(&write_in_init, "WriteInit");
    // kotlinc writes the shared cell from `<init>` through its constructor parameter alone:
    // `WriteInit(Ref$ObjectRef<String>)` declares no field.
    assert!(write_init_cls.fields.is_empty());
    assert_eq!(write_init_cls.ctor_args[0].field_index, None);
}

#[test]
fn property_reference_delegate_keeps_capture_storage_while_ordinary_delegate_retires_it() {
    let member_ref = completed_source(
        "// WITH_STDLIB\n\
         interface I { var z: String }\n\
         class X { var p: String = \"Fail\" }\n\
         class A {\n\
             val x = X()\n\
             val y = object : I {\n\
                 override var z: String by x::p\n\
             }\n\
         }\n",
    );
    let obj = member_ref
        .classes
        .iter()
        .find(|c| c.is_anonymous_object)
        .expect("anonymous object");
    assert!(obj.fields.iter().any(|f| f.name == "this$0"));

    let local_ref = completed_source(
        "// WITH_STDLIB\n\
         interface I { var z: String }\n\
         class X { var p: String = \"Fail\" }\n\
         fun foo(): I {\n\
             val x = X()\n\
             return object : I {\n\
                 override var z: String by x::p\n\
             }\n\
         }\n",
    );
    let local_obj = local_ref
        .classes
        .iter()
        .find(|c| c.is_anonymous_object)
        .expect("anonymous object");
    assert!(local_obj.fields.iter().any(|f| f.name == "x"));

    let ordinary_del = completed_source(
        "import kotlin.reflect.KProperty\n\
         interface I { val z: String }\n\
         class D(val v: String) { operator fun getValue(t: Any?, p: KProperty<*>) = v }\n\
         class A {\n\
             val x = \"OK\"\n\
             fun make(s: String) = D(s)\n\
             val y = object : I { override val z: String by make(x) }\n\
         }\n",
    );
    let ord_obj = ordinary_del
        .classes
        .iter()
        .find(|c| c.is_anonymous_object)
        .expect("anonymous object");
    assert!(!ord_obj.fields.iter().any(|f| f.name == "this$0"));
}

#[test]
fn contextual_property_reference_delegate_retires_capture_storage() {
    let contextual_del = completed_source_with_features(
        "// WITH_STDLIB\n\
         context(s: String)\n\
         val pair: String\n\
             get() = s\n\
         fun foo(): String = context(\"OK\") {\n\
             class Local {\n\
                 val delegated by ::pair\n\
             }\n\
             Local().delegated\n\
         }\n",
        &["ContextParameters", "CallableReferencesToContextual"],
    );
    let local_cls = contextual_del
        .classes
        .iter()
        .find(|c| c.is_local_class)
        .expect("local class");
    assert_eq!(
        local_cls
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["delegated$delegate"]
    );
    assert_eq!(local_cls.constructor_prefix_count, 1);
    assert!(!local_cls.ctor_args[0].is_field);
    assert_eq!(local_cls.ctor_args[0].field_index, None);
}

#[test]
fn constructor_only_local_delegate_captures_omit_fields_and_member_uses_keep_them() {
    let source = "\
        class Delegate(var value: String) {\n\
            operator fun getValue(thisRef: Any?, prop: Any?) = value\n\
            operator fun setValue(thisRef: Any?, prop: Any?, v: String) { value = v }\n\
        }\n\
        fun test() {\n\
            var x by Delegate(\"O\")\n\
            class ReadInit { val v = x }\n\
            class WriteInit { init { x = \"A\" } }\n\
            class LambdaRead { val fn = { x } }\n\
            class LambdaWrite { val fn = { x = \"B\" } }\n\
            class ReadBoth { val v = x; fun m() = x }\n\
            data class DataInit(val y: Int) { val v = x }\n\
            class ObjInInit { val v = object { val inner = x }.inner }\n\
            class ObjInMethod { fun m() = object { val inner = x }.inner }\n\
            ReadInit(); WriteInit(); LambdaRead(); LambdaWrite()\n\
            ReadBoth(); DataInit(0); ObjInInit(); ObjInMethod()\n\
        }\n";
    let ir = completed_source(source);
    let local_named = |name: &str| -> &crate::ir::IrClass {
        ir.classes
            .iter()
            .enumerate()
            .find(|(id, _)| {
                ir.local_class_name_provenance
                    .get(&(*id as ClassId))
                    .and_then(|p| p.segments.last())
                    .map(String::as_str)
                    == Some(name)
            })
            .map(|(_, c)| c)
            .unwrap_or_else(|| panic!("missing local class {name}"))
    };

    for name in [
        "ReadInit",
        "WriteInit",
        "LambdaRead",
        "LambdaWrite",
        "ObjInInit",
    ] {
        let cls = local_named(name);
        assert!(
            !cls.fields.iter().any(|f| f.name.ends_with("$delegate")),
            "{name} unexpectedly kept delegate field: {:?}",
            cls.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
        );
        assert_eq!(cls.constructor_prefix_count, 1, "{name}");
        assert!(!cls.ctor_args[0].is_field, "{name}");
        assert_eq!(cls.ctor_args[0].field_index, None, "{name}");
    }

    let anon_objs: Vec<_> = ir
        .classes
        .iter()
        .filter(|c| c.is_anonymous_object)
        .collect();
    assert_eq!(anon_objs.len(), 2);
    for obj in anon_objs {
        assert!(
            !obj.fields.iter().any(|f| f.name.ends_with("$delegate")),
            "inner anonymous object {} unexpectedly kept delegate field: {:?}",
            obj.fq_name(),
            obj.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
        );
        assert_eq!(obj.constructor_prefix_count, 1);
        assert!(!obj.ctor_args[0].is_field);
        assert_eq!(obj.ctor_args[0].field_index, None);
    }

    for name in ["ReadBoth", "DataInit", "ObjInMethod"] {
        let cls = local_named(name);
        assert!(
            cls.fields.iter().any(|f| f.name.ends_with("$delegate")),
            "{name} must keep delegate field: {:?}",
            cls.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
        );
        assert!(cls.ctor_args[0].is_field, "{name}");
        assert!(cls.ctor_args[0].field_index.is_some(), "{name}");
    }
}
