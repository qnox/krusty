use super::*;
use krusty::fir::DeclarationId;
use krusty::ir::{
    FnParamInfo, IrCapturedDeclaration, IrCapturingCallable, IrCtorArg, IrCtorParameterProvenance,
    IrFunction, IrValueCapture,
};
use krusty::types::{ContextParameterKind, Ty};

pub(crate) fn original_prefix() -> (IrFile, DeclarationId, u32) {
    let mut ir = IrFile::default();
    let owner = DeclarationId::from_raw(11);
    let outer = krusty::types::type_name("Outer");
    let mut class = IrClass::synthetic(krusty::types::type_name("Original"));
    class.constructor_prefix_count = 1;
    class.ctor_args.push(IrCtorArg {
        name: None,
        context_kind: ContextParameterKind::None,
        ty: Ty::obj_name(outer),
        declared_ty: None,
        is_field: false,
        field_index: None,
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: Some(IrConstructorCapture {
            source_name: "outer".into(),
            receiver: Some(IrCapturedReceiver::Enclosing {
                classifier: outer,
                owner: None,
            }),
            crossinline_parameter: None,
            inlined: false,
            shared_cell: false,
        }),
        provenance: IrCtorParameterProvenance::Capture,
        capture_identity: Some(krusty::fir::ClassCaptureIdentity::EnclosingClass(outer)),
    });
    let class = ir.add_class(class);
    ir.checked_classifier_classes.insert(owner, class);
    (ir, owner, class)
}

pub(crate) fn identity(owner: DeclarationId, parameter: u32) -> IrParameterIdentity {
    IrParameterIdentity::captured_value(
        None,
        0,
        IrValueCapture {
            declaration: IrCapturedDeclaration::ConstructorReceiver { owner, parameter },
            capturer: IrCapturingCallable::Lambda,
            crossinline_parameter: None,
        },
    )
}

#[test]
fn fieldless_prefix_keeps_distinct_local_and_constructor_surfaces() {
    let (mut ir, owner, class) = original_prefix();
    let names = constructor_receiver(&ir, owner, 0).expect("exact receiver prefix");
    assert_eq!(
        (names.field, names.parameter),
        ("this$0".into(), "$receiver".into())
    );
    let parameter = identity(owner, 0);
    let ty = ir.classes[class as usize].ctor_args[0].ty;
    let function = ir.add_fun(IrFunction {
        name: "helper".into(),
        params: vec![ty],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![parameter.clone()]));
    let locals = crate::parameter_names::function_locals(&ir, function, &[ty]);
    assert_eq!(locals, Some(vec![Some("this$0".into())]));
    let parameters = SuspendLambdaParameters::new(vec![parameter.clone()], 0, vec![], None);
    let names = suspend_lambda_capture(&ir, &parameters, &parameter);
    assert_eq!(
        (names.field, names.parameter),
        ("this$0".into(), "$receiver".into())
    );
}

#[test]
fn original_prefix_identity_survives_copy_transport_removal() {
    let (mut ir, owner, class) = original_prefix();
    let function = ir.add_fun(IrFunction {
        name: "helper".into(),
        params: vec![ir.classes[class as usize].ctor_args[0].ty],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    ir.facts_mut(function).params = Some(FnParamInfo::identities(vec![identity(owner, 0)]));
    let shape = ir.functions[function as usize].clone();
    let cloned =
        krusty::ir::test_support::clone_class_method(&mut ir, function, shape, &Default::default());
    let mut copy = ir.classes[class as usize].clone();
    copy.fq_name = krusty::types::type_name("SpecializedCopy");
    copy.ctor_args.remove(0);
    copy.constructor_prefix_count = 0;
    ir.add_class(copy);
    assert_eq!(
        ir.function_parameter_identities(cloned),
        ir.function_parameter_identities(function)
    );
    let names = constructor_receiver(&ir, owner, 0).expect("original prefix remains authentic");
    assert_eq!(names.field, "this$0");
    assert_eq!(ir.checked_classifier_classes[&owner], class);
}

/// The original prefix with a second receiver capture of type `other`, spelled by `receiver` and
/// stored before the first one.
fn two_receiver_prefix(
    other: krusty::types::TypeName,
    receiver: impl Fn(krusty::types::TypeName) -> IrCapturedReceiver,
) -> (IrFile, DeclarationId) {
    let (mut ir, owner, class) = original_prefix();
    let mut second = ir.classes[class as usize].ctor_args[0].clone();
    second.ty = Ty::obj_name(other);
    second.capture.as_mut().unwrap().receiver = Some(receiver(other));
    second.capture_identity = Some(krusty::fir::ClassCaptureIdentity::EnclosingClass(other));
    ir.classes[class as usize].ctor_args.push(second);
    ir.classes[class as usize].constructor_prefix_count = 2;
    ir.class_capture_order.insert(class, vec![1, 0].into());
    (ir, owner)
}

#[test]
fn full_prefix_order_numbers_the_enclosing_instances() {
    let other = krusty::types::type_name("OtherOuter");
    let (ir, owner) = two_receiver_prefix(other, |classifier| IrCapturedReceiver::Enclosing {
        classifier,
        owner: None,
    });
    assert_eq!(constructor_receiver(&ir, owner, 1).unwrap().field, "this$0");
    assert_eq!(constructor_receiver(&ir, owner, 0).unwrap().field, "this$1");
}

#[test]
fn full_prefix_order_disambiguates_equal_receiver_spellings() {
    let other = krusty::types::type_name("OtherOuter");
    let labelled = |_| IrCapturedReceiver::Lambda(Some("run".into()));
    let (mut ir, owner) = two_receiver_prefix(other, labelled);
    let class = ir.checked_classifier_classes[&owner];
    ir.classes[class as usize].ctor_args[0]
        .capture
        .as_mut()
        .unwrap()
        .receiver = Some(labelled(other));
    assert_eq!(
        constructor_receiver(&ir, owner, 1).unwrap().field,
        "$this_run"
    );
    assert_eq!(
        constructor_receiver(&ir, owner, 0).unwrap().field,
        "$this_run$1"
    );
}

#[test]
fn exact_owner_and_role_prevent_same_typed_value_reinterpretation() {
    let (mut ir, owner, class) = original_prefix();
    assert!(constructor_receiver(&ir, DeclarationId::from_raw(12), 0).is_none());
    assert!(constructor_receiver(&ir, owner, 1).is_none());
    let argument = &mut ir.classes[class as usize].ctor_args[0];
    argument.capture.as_mut().unwrap().receiver = None;
    assert!(constructor_receiver(&ir, owner, 0).is_none());
    let argument = &mut ir.classes[class as usize].ctor_args[0];
    argument.capture = None;
    argument.provenance = IrCtorParameterProvenance::EnclosingInstance;
    assert!(constructor_receiver(&ir, owner, 0).is_none());
}

#[test]
fn exact_enum_entry_owner_uses_the_existing_checked_owner_alternative() {
    let (mut ir, owner, class) = original_prefix();
    ir.checked_classifier_classes.remove(&owner);
    ir.checked_enum_entry_classes.insert(owner, class);
    assert_eq!(constructor_receiver(&ir, owner, 0).unwrap().field, "this$0");
}

#[test]
fn same_typed_callable_receiver_keeps_its_recorded_role() {
    let (mut ir, owner, class) = original_prefix();
    ir.classes[class as usize].ctor_args[0]
        .capture
        .as_mut()
        .unwrap()
        .receiver = Some(IrCapturedReceiver::Callable {
        label: "extension".into(),
        owner: CapturedCallableOwner::Declaration,
    });
    let names = constructor_receiver(&ir, owner, 0).unwrap();
    assert_eq!(
        (names.field, names.parameter),
        ("$this_extension".into(), "$receiver".into())
    );
}

fn capture_arg(
    source_name: &str,
    receiver: Option<IrCapturedReceiver>,
    field_index: Option<u32>,
) -> IrCtorArg {
    IrCtorArg {
        name: None,
        context_kind: ContextParameterKind::None,
        ty: Ty::obj("java/lang/Object"),
        declared_ty: None,
        is_field: field_index.is_some(),
        field_index,
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: Some(IrConstructorCapture {
            source_name: source_name.into(),
            receiver,
            crossinline_parameter: None,
            inlined: false,
            shared_cell: false,
        }),
        provenance: IrCtorParameterProvenance::Capture,
        capture_identity: None,
    }
}

fn capture_pairs(args: Vec<IrCtorArg>) -> Vec<(String, String)> {
    let ir = IrFile::default();
    let mut class = IrClass::synthetic(krusty::types::type_name("Captured"));
    class.ctor_args = args;
    class_captures(&ir, &class)
        .into_iter()
        .map(|entry| {
            let names = entry.expect("capture argument has capture names");
            (names.parameter, names.field)
        })
        .collect()
}

fn enclosing_capture(name: &str, field_index: Option<u32>) -> IrCtorArg {
    capture_arg(
        name,
        Some(IrCapturedReceiver::Enclosing {
            classifier: krusty::types::type_name(name),
            owner: None,
        }),
        field_index,
    )
}

fn extension_capture(label: &str, field_index: Option<u32>) -> IrCtorArg {
    capture_arg(
        label,
        Some(IrCapturedReceiver::Callable {
            label: label.into(),
            owner: CapturedCallableOwner::Declaration,
        }),
        field_index,
    )
}

#[test]
fn multiple_captured_receivers_keep_unnumbered_receiver_lvt() {
    let pairs = capture_pairs(vec![
        enclosing_capture("Outer", Some(0)),
        extension_capture("ext", Some(1)),
    ]);
    assert_eq!(
        pairs,
        vec![
            ("$receiver".to_string(), "this$0".to_string()),
            ("$receiver".to_string(), "$this_ext".to_string()),
        ]
    );
}

#[test]
fn captured_value_named_receiver_does_not_collide_with_receiver_lvt() {
    let pairs = capture_pairs(vec![
        enclosing_capture("Outer", Some(0)),
        extension_capture("ext", Some(1)),
        capture_arg("receiver", None, Some(2)),
    ]);
    assert_eq!(
        pairs,
        vec![
            ("$receiver".to_string(), "this$0".to_string()),
            ("$receiver".to_string(), "$this_ext".to_string()),
            ("$receiver".to_string(), "$receiver".to_string()),
        ]
    );
}

#[test]
fn captured_value_colliding_with_receiver_ir_name_is_numbered() {
    let pairs = capture_pairs(vec![
        extension_capture("ext", Some(0)),
        capture_arg("this_ext", None, Some(1)),
    ]);
    assert_eq!(
        pairs,
        vec![
            ("$receiver".to_string(), "$this_ext".to_string()),
            ("$this_ext$1".to_string(), "$this_ext$1".to_string()),
        ]
    );
}

#[test]
fn unstored_and_stored_same_named_value_captures_keep_separate_namespaces() {
    let pairs = capture_pairs(vec![
        capture_arg("c", None, None),
        capture_arg("c", None, Some(0)),
    ]);
    assert_eq!(
        pairs,
        vec![
            ("$c".to_string(), "$c".to_string()),
            ("$c$1".to_string(), "$c".to_string()),
        ]
    );
}

#[test]
fn value_class_constructor_and_member_receiver_captures() {
    use krusty::ir::{IrEnclosure, IrGeneratedParameterRole, IrLambdaForm, IrLambdaOrigin};

    let value_class = krusty::types::type_name("demo/Value");
    let mut ir = IrFile::default();
    let mut owner_class = IrClass::synthetic(value_class);

    let add_static = |ir: &mut IrFile, params: Vec<Ty>| {
        ir.add_fun(IrFunction {
            name: "impl".into(),
            params,
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        })
    };

    let primary_ctor = add_static(&mut ir, vec![Ty::String]);
    ir.jvm_value_class_constructor_impls.insert(primary_ctor, 0);
    owner_class.methods.push(primary_ctor);

    let secondary_ctor = add_static(&mut ir, vec![Ty::Int]);
    ir.jvm_value_class_constructor_impls
        .insert(secondary_ctor, 1);
    owner_class.methods.push(secondary_ctor);

    let member = add_static(&mut ir, vec![Ty::String]);
    ir.jvm_value_class_receiver_impls.insert(member);
    ir.facts_mut(member).params = Some(FnParamInfo::identities(vec![
        IrParameterIdentity::generated(IrGeneratedParameterRole::ValueClassCarrier, None),
    ]));
    owner_class.methods.push(member);

    ir.add_class(owner_class);

    let lambda_fn = add_static(&mut ir, vec![Ty::String]);
    ir.lambda_origins.insert(
        lambda_fn,
        IrLambdaOrigin {
            identity: 0,
            lexical_owner: None,
            enclosing_name: "constructor_impl".into(),
            binding_name: None,
            ordinal: 0,
            implementation_name: "constructor_impl".into(),
            implementation_ordinal: 0,
            receiver_parameter: None,
            label: None,
            form: IrLambdaForm::Literal,
            explicit_suspend: false,
            restricted_receiver: false,
            enhanced_result: false,
            result_spelling: Default::default(),
            class_provenance: None,
            deep_copy: false,
        },
    );
    let anon_fn = add_static(&mut ir, vec![Ty::String]);
    ir.lambda_origins.insert(
        anon_fn,
        IrLambdaOrigin {
            identity: 1,
            lexical_owner: None,
            enclosing_name: "constructor_impl".into(),
            binding_name: None,
            ordinal: 1,
            implementation_name: "constructor_impl".into(),
            implementation_ordinal: 1,
            receiver_parameter: None,
            label: None,
            form: IrLambdaForm::AnonymousFunction,
            explicit_suspend: false,
            restricted_receiver: false,
            enhanced_result: false,
            result_spelling: Default::default(),
            class_provenance: None,
            deep_copy: false,
        },
    );
    let local_fn = add_static(&mut ir, vec![Ty::String]);

    assert!(prefix_local_capture(&ir, lambda_fn));
    assert!(!prefix_local_capture(&ir, anon_fn));
    assert!(!prefix_local_capture(&ir, local_fn));

    let receivers = vec![IrCapturedReceiver::Enclosing {
        classifier: value_class,
        owner: None,
    }];

    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(primary_ctor),
                written_in: None,
                prefix_local_capture: true,
            },
        ),
        ("$tmp0".to_string(), false)
    );
    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(primary_ctor),
                written_in: None,
                prefix_local_capture: false,
            },
        ),
        ("tmp0".to_string(), false)
    );
    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(secondary_ctor),
                written_in: None,
                prefix_local_capture: true,
            },
        ),
        ("$tmp0_$this".to_string(), false)
    );
    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(secondary_ctor),
                written_in: None,
                prefix_local_capture: false,
            },
        ),
        ("tmp0_$this".to_string(), false)
    );
    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(member),
                written_in: None,
                prefix_local_capture: true,
            },
        ),
        ("$arg0".to_string(), false)
    );
    assert_eq!(
        realized_receiver(
            &ir,
            &receivers,
            0,
            ReceiverSite {
                container: Some(member),
                written_in: None,
                prefix_local_capture: false,
            },
        ),
        ("$arg0".to_string(), false)
    );

    // Local classes written directly in primary/secondary constructors still prefix the field
    // (`$tmp0` / `$tmp0_$this`) and parameter.
    for (container, expected) in [(primary_ctor, "$tmp0"), (secondary_ctor, "$tmp0_$this")] {
        let mut local_class = IrClass::synthetic(krusty::types::type_name("demo/Value$Local"));
        local_class.enclosure = Some(IrEnclosure::Function(container));
        local_class.ctor_args = vec![enclosing_capture("demo/Value", Some(0))];
        let captures = class_captures(&ir, &local_class);
        let names = captures[0].as_ref().expect("captured value-class receiver");
        assert_eq!(
            (&names.parameter, &names.field),
            (&expected.to_string(), &expected.to_string())
        );
    }

    // Lifted local callables capturing through a local class's constructor follow the same rule as
    // direct captures: lambda literals keep `$tmp0`, while anonymous and local functions drop `$`.
    let local_owner = DeclarationId::from_raw(77);
    let mut local_class = IrClass::synthetic(krusty::types::type_name("demo/Value$Local"));
    local_class.enclosure = Some(IrEnclosure::Function(primary_ctor));
    local_class.constructor_prefix_count = 1;
    local_class.ctor_args = vec![enclosing_capture("demo/Value", Some(0))];
    let local_class_id = ir.add_class(local_class);
    ir.checked_classifier_classes
        .insert(local_owner, local_class_id);

    assert_eq!(
        lifted_constructor_receiver(&ir, lambda_fn, local_owner, 0),
        Some("$tmp0".to_string())
    );
    assert_eq!(
        lifted_constructor_receiver(&ir, anon_fn, local_owner, 0),
        Some("tmp0".to_string())
    );
    assert_eq!(
        lifted_constructor_receiver(&ir, local_fn, local_owner, 0),
        Some("tmp0".to_string())
    );
}
