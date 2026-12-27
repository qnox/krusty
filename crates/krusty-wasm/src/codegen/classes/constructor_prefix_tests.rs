use super::check_supported;
use krusty::fir::ClassCaptureIdentity;
use krusty::ir::{
    ClassId, IrCapturedReceiver, IrClass, IrConstructorCapture, IrCtorParameterProvenance, IrExpr,
    IrFile,
};
use krusty::types::{type_name, Ty};

fn enum_receiver_slots(ir: &IrFile) -> Vec<(ClassId, u32)> {
    ir.classes
        .iter()
        .enumerate()
        .flat_map(|(class, declaration)| {
            declaration
                .ctor_args
                .iter()
                .enumerate()
                .filter_map(move |(parameter, argument)| {
                    let IrCapturedReceiver::Enclosing {
                        owner: Some(owner), ..
                    } = argument.capture.as_ref()?.receiver.as_ref()?
                    else {
                        return None;
                    };
                    (owner.kind == krusty::fir::EnclosingInstanceKind::EnumEntry)
                        .then_some((class as ClassId, parameter as u32))
                })
        })
        .collect()
}

#[test]
fn whole_entry_property_programs_keep_their_checked_enclosing_receiver_transport() {
    for (stem, source) in [
        (
            "DeepInnerEntryReceiver",
            include_str!("../../../../../tests/box_regressions/deepInnerClassInEnumEntryClass2.kt"),
        ),
        (
            "EntryWriteReceiver",
            include_str!("../../../../../tests/box_regressions/enumEntryPropertyReceiverWrites.kt"),
        ),
        (
            "EntrySetterReceiver",
            include_str!("../../../../../tests/box_regressions/enumEntryPropertyCustomSetter.kt"),
        ),
        (
            "EntryFunctionReceiver",
            include_str!(
                "../../../../../tests/box_regressions/enumEntryReceiverFunctionProperty.kt"
            ),
        ),
    ] {
        let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
            source, stem,
        );
        let slots = enum_receiver_slots(&ir);
        assert!(
            !slots.is_empty(),
            "{stem}: a checked entry receiver is required"
        );
        for (class, _) in slots {
            assert_eq!(check_supported(&ir, class), Ok(()), "{stem}");
        }
    }
}

#[test]
fn entry_receiver_roles_require_the_exact_declaration_enum_and_subclass() {
    type Mutation = fn(&mut IrFile, ClassId, u32, krusty::fir::DeclarationId);
    let mutations: &[(&str, Mutation)] = &[
        ("missing entry registry", |ir, _, _, owner| {
            ir.checked_enum_entry_classes.remove(&owner);
        }),
        ("missing checked entry body", |ir, _, _, owner| {
            ir.checked_enum_entry_bodies.remove(&owner);
        }),
        ("conflicting declaration role", |ir, _, _, owner| {
            ir.checked_classifier_classes
                .insert(owner, ir.checked_enum_entry_classes[&owner]);
        }),
        ("ambiguous entry class", |ir, _, _, owner| {
            ir.checked_enum_entry_classes.insert(
                krusty::fir::DeclarationId::from_raw(u32::MAX),
                ir.checked_enum_entry_classes[&owner],
            );
        }),
        ("wrong entry declaration", |ir, _, _, owner| {
            ir.checked_enum_entry_bodies
                .get_mut(&owner)
                .unwrap()
                .declaration = krusty::fir::DeclarationId::from_raw(u32::MAX);
        }),
        ("wrong enum role", |ir, _, _, owner| {
            let enumeration = ir.checked_enum_entry_bodies[&owner].class;
            ir.classes[enumeration as usize].is_enum = false;
        }),
        ("wrong entry role", |ir, _, _, owner| {
            let entry = ir.checked_enum_entry_classes[&owner];
            ir.classes[entry as usize].is_enum_entry = false;
        }),
        ("wrong entry ordinal", |ir, _, _, owner| {
            ir.checked_enum_entry_bodies
                .get_mut(&owner)
                .unwrap()
                .ordinal = u32::MAX;
        }),
        ("missing selected subclass", |ir, _, _, owner| {
            let entry = &ir.checked_enum_entry_bodies[&owner];
            ir.classes[entry.class as usize].enum_entries[entry.ordinal as usize].subclass = None;
        }),
        ("wrong superclass", |ir, _, _, owner| {
            let entry = ir.checked_enum_entry_classes[&owner];
            ir.classes[entry as usize].superclass = type_name("kotlin/Any");
        }),
        ("wrong semantic capture type", |ir, class, parameter, _| {
            ir.classes[class as usize].ctor_args[parameter as usize].ty = Ty::Int;
        }),
        ("missing logical identity", |ir, class, parameter, _| {
            ir.class_capture_identities.remove(&(class, parameter));
        }),
        ("missing pre-super store", |ir, class, _, _| {
            ir.classes[class as usize].pre_super_param_fields.clear();
        }),
    ];
    let original = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/enumEntryPropertyReceiverWrites.kt"),
        "EntryReceiverOwnership",
    );
    let (class, parameter) = enum_receiver_slots(&original)
        .into_iter()
        .find(|&(class, parameter)| {
            original.classes[class as usize].ctor_args[parameter as usize].is_field
        })
        .expect("the nested member retains its checked entry instance");
    let IrCapturedReceiver::Enclosing {
        owner: Some(owner), ..
    } = original.classes[class as usize].ctor_args[parameter as usize]
        .capture
        .as_ref()
        .unwrap()
        .receiver
        .as_ref()
        .unwrap()
    else {
        panic!("a checked enclosing receiver")
    };
    assert_eq!(check_supported(&original, class), Ok(()));
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for (label, mutation) in mutations {
        let mut ir = copy_transport(&original);
        mutation(&mut ir, class, parameter, owner.declaration);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
}

fn check_class(class: &IrClass) -> Result<(), super::Unsupported> {
    let mut ir = IrFile::default();
    ir.classes.push(class.clone());
    check_supported(&ir, 0)
}

fn forwarded_classes() -> Vec<IrClass> {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/nestedAnonymousConstructionOrder.kt"),
        "NestedAnonymousConstructionOrder",
    );
    let classes = ir
        .classes
        .into_iter()
        .filter(|class| class.is_local_class)
        .collect::<Vec<_>>();
    assert_eq!(classes.len(), 2, "both anonymous constructor declarations");
    for (base, prefix) in [("Leaf", 0), ("Container", 1)] {
        let matching = classes
            .iter()
            .filter(|class| {
                class
                    .supertypes
                    .iter()
                    .any(|ty| ty.kotlin_class_internal() == Some(type_name(base)))
            })
            .collect::<Vec<_>>();
        let [class] = matching.as_slice() else {
            panic!("one anonymous subclass of {base}")
        };
        assert_eq!(class.constructor_prefix_count, prefix);
        assert_eq!(class.ctor_args.len(), prefix as usize);
    }
    classes
}

#[test]
fn forwarded_super_constructor_operands_are_ordinary_values() {
    for class in forwarded_classes() {
        assert_eq!(check_class(&class), Ok(()));
    }
}

#[test]
fn an_anonymous_object_forwards_the_enclosing_dispatch_receiver() {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/anonymousObjectEnclosingThis.kt"),
        "AnonymousObjectEnclosingThis",
    );
    let anonymous = ir
        .classes
        .iter()
        .enumerate()
        .filter(|(_, class)| class.is_anonymous_object)
        .collect::<Vec<_>>();
    assert_eq!(anonymous.len(), 1, "one anonymous object");
    let (id, class) = anonymous[0];
    let id = id as ClassId;
    let described = prefix_summary(&ir, id);
    let host = ir
        .classes
        .iter()
        .find(|candidate| candidate.fq_name() == "Host")
        .unwrap_or_else(|| {
            panic!(
                "Host among {:?}",
                ir.classes
                    .iter()
                    .map(|candidate| candidate.fq_name())
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(class.constructor_prefix_count, 1, "{described}");
    assert_eq!(class.ctor_args.len(), 1, "{described}");
    assert!(class.pre_super_param_fields.is_empty(), "{described}");
    assert!(
        class
            .ctor_args
            .iter()
            .all(|argument| argument.provenance == IrCtorParameterProvenance::Value),
        "{described}"
    );
    let argument = &class.ctor_args[0];
    assert_eq!(argument.anonymous_super_forward, Some(1), "{described}");
    assert!(!argument.is_field, "{described}");
    assert_eq!(argument.field_index, None, "{described}");
    assert!(argument.capture_identity.is_none(), "{described}");
    let capture = argument
        .capture
        .as_ref()
        .expect("the enclosing receiver is named on the parameter");
    assert_eq!(capture.source_name.as_ref(), "this", "{described}");
    assert!(!capture.inlined, "{described}");
    assert_eq!(capture.crossinline_parameter, None, "{described}");
    match capture.receiver.as_ref() {
        Some(IrCapturedReceiver::Enclosing {
            classifier,
            owner: None,
        }) => assert_eq!(*classifier, host.fq_name, "{described}"),
        other => panic!("enclosing dispatch receiver, got {other:?}\n{described}"),
    }
    assert_eq!(class.super_args.len(), 1, "{described}");
    assert!(
        matches!(ir.expr(class.super_args[0]), IrExpr::GetValue(1)),
        "the superclass call reads the forwarded receiver\n{described}"
    );
    assert_eq!(
        check_supported(&ir, id),
        Ok(()),
        "the class uses the enclosing receiver\n{described}"
    );

    let mut renamed = copy_transport(&ir);
    renamed.classes[id as usize].ctor_args[0]
        .capture
        .as_mut()
        .unwrap()
        .source_name = "host".into();
    assert_eq!(
        check_supported(&renamed, id),
        Ok(()),
        "the parameter spelling is not the receiver\n{described}"
    );

    let mut library = copy_transport(&ir);
    {
        let argument = &mut library.classes[id as usize].ctor_args[0];
        argument.provenance = IrCtorParameterProvenance::Capture;
        argument.anonymous_super_forward = None;
        argument.ty = Ty::obj_name(host.fq_name);
    }
    assert_eq!(
        check_supported(&library, id),
        Ok(()),
        "a library body captures the same unowned enclosing receiver\n{described}"
    );
    library.classes[id as usize].ctor_args[0].capture_identity =
        Some(ClassCaptureIdentity::Receiver(0));
    library
        .class_capture_identities
        .insert((id, 0), ClassCaptureIdentity::Receiver(0));
    assert_eq!(
        check_supported(&library, id),
        Err(format!(
            "a class capturing its surroundings (`{}`)",
            class.fq_name()
        )),
        "a closure identity is a checked capture, not the unowned receiver"
    );

    let mut local = copy_transport(&ir);
    local.classes[id as usize].ctor_args[0]
        .capture
        .as_mut()
        .unwrap()
        .receiver = None;
    assert_eq!(
        check_supported(&local, id),
        Err(format!(
            "a class capturing its surroundings (`{}`)",
            class.fq_name()
        )),
        "a captured local is not the enclosing receiver"
    );
}

fn prefix_summary(ir: &IrFile, id: ClassId) -> String {
    let class = &ir.classes[id as usize];
    let arguments = class
        .ctor_args
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            format!(
                "[{index}] {:?} forward={:?} field={}/{:?} identity={:?} ty={:?} capture={:?}",
                argument.provenance,
                argument.anonymous_super_forward,
                argument.is_field,
                argument.field_index,
                argument.capture_identity,
                argument.ty,
                argument.capture
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{} inner={} prefix={} args={}\n{arguments}",
        class.fq_name(),
        class.is_inner_class,
        class.constructor_prefix_count,
        class.ctor_args.len()
    )
}

#[test]
fn stored_value_captures_use_the_existing_constructor_field_transport() {
    for (file, source) in [
        (
            "RetainedLexicalValueIdentity",
            include_str!("../../../../../tests/box_regressions/retainedLexicalValueIdentity.kt"),
        ),
        (
            "StoredClassCapturePrefixes",
            include_str!("../../../../../tests/box_regressions/storedClassCapturePrefixes.kt"),
        ),
    ] {
        let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
            source, file,
        );
        let captured = ir
            .classes
            .iter()
            .enumerate()
            .filter(|(_, class)| {
                class
                    .ctor_args
                    .iter()
                    .any(|argument| argument.capture.is_some())
            })
            .map(|(id, _)| id as ClassId)
            .collect::<Vec<_>>();
        assert!(
            !captured.is_empty(),
            "whole source must produce captured classifiers"
        );
        for id in captured {
            assert_eq!(
                check_supported(&ir, id),
                Ok(()),
                "{}",
                ir.classes[id as usize].fq_name()
            );
        }
    }
}

#[test]
fn constructor_only_value_captures_use_parameters_without_capture_fields() {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/constructorOnlyClassCaptures.kt"),
        "ConstructorOnlyClassCaptures",
    );
    let captured = ir
        .classes
        .iter()
        .enumerate()
        .filter(|(_, class)| class.constructor_prefix_count != 0)
        .collect::<Vec<_>>();
    assert_eq!(
        captured.len(),
        2,
        "superclass and delegate constructor inputs"
    );
    for (id, class) in captured {
        assert_eq!(class.constructor_prefix_count, 2);
        assert_eq!(class.ctor_args.len(), 2);
        assert_eq!(class.pre_super_param_fields, []);
        for argument in &class.ctor_args {
            assert_eq!(argument.provenance, IrCtorParameterProvenance::Capture);
            assert!(argument.capture.is_some());
            assert!(!argument.is_field);
            assert_eq!(argument.field_index, None);
        }
        assert_eq!(check_supported(&ir, id as ClassId), Ok(()));
    }
}

#[test]
fn stored_and_constructor_only_captures_keep_independent_field_and_parameter_slots() {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/mixedConstructorClassCaptures.kt"),
        "MixedConstructorClassCaptures",
    );
    let captured = ir
        .classes
        .iter()
        .enumerate()
        .filter(|(_, class)| class.constructor_prefix_count != 0)
        .collect::<Vec<_>>();
    let [(id, class)] = captured.as_slice() else {
        panic!("the complete source has one captured classifier");
    };
    assert_eq!(class.constructor_prefix_count, 2);
    assert_eq!(class.ctor_args.len(), 2);
    assert_eq!(class.fields.len(), 1);
    let stored = class
        .ctor_args
        .iter()
        .enumerate()
        .filter(|(_, argument)| argument.is_field)
        .collect::<Vec<_>>();
    let [(parameter, argument)] = stored.as_slice() else {
        panic!("one capture survives into the member body");
    };
    assert_eq!(argument.ty, Ty::String);
    assert_eq!(argument.field_index, Some(0));
    assert_eq!(class.pre_super_param_fields, [(*parameter as u32, 0)]);
    let constructor_only = &class.ctor_args[1 - *parameter];
    assert_eq!(constructor_only.ty, Ty::Int);
    assert!(!constructor_only.is_field);
    assert_eq!(constructor_only.field_index, None);
    assert_eq!(check_supported(&ir, *id as ClassId), Ok(()));
}

#[test]
fn constructor_only_captures_reject_inconsistent_transport_roles() {
    type Mutation = fn(&mut IrFile, ClassId, u32);
    let mutations: &[(&str, Mutation)] = &[
        ("field flag without storage", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].is_field = true;
        }),
        ("field index without storage", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].field_index = Some(0);
        }),
        (
            "constructor-only parameter stored before super",
            |ir, id, p| {
                ir.classes[id as usize].pre_super_param_fields.push((p, 0));
            },
        ),
        ("mixed forward role", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].anonymous_super_forward = Some(1);
        }),
        ("missing capture payload", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].capture = None;
        }),
        ("receiver capture", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize]
                .capture
                .as_mut()
                .unwrap()
                .receiver = Some(IrCapturedReceiver::Lambda(None));
        }),
        ("identity registry mismatch", |ir, id, p| {
            ir.class_capture_identities
                .insert((id, p), ClassCaptureIdentity::Receiver(7));
        }),
        ("receiver identity", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].capture_identity =
                Some(ClassCaptureIdentity::Receiver(7));
            ir.class_capture_identities
                .insert((id, p), ClassCaptureIdentity::Receiver(7));
        }),
        ("shared capture field", |ir, id, _| {
            // A mark whose element is not the capture's declared type is not a shared cell.
            ir.shared_class_capture_fields
                .insert((id, 0), Ty::ty_param("Marked", Ty::obj("kotlin/Any")));
        }),
        ("shared superclass edge", |ir, id, _| {
            ir.shared_super_capture_parameters
                .insert((id, 0), Ty::String);
        }),
        ("shared secondary superclass edge", |ir, id, _| {
            ir.shared_secondary_super_capture_parameters
                .insert((id, 0, 0), Ty::String);
        }),
    ];
    let original = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/constructorOnlyClassCaptures.kt"),
        "ConstructorOnlyClassCaptures",
    );
    let class = original
        .classes
        .iter()
        .position(|class| class.constructor_prefix_count != 0)
        .expect("a real constructor-only capture") as ClassId;
    assert_eq!(check_supported(&original, class), Ok(()));
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for (label, mutate) in mutations {
        let mut ir = copy_transport(&original);
        mutate(&mut ir, class, 0);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
}

#[test]
fn capture_storage_and_unproven_prefix_roles_still_decline() {
    let original = forwarded_classes()
        .into_iter()
        .find(|class| class.constructor_prefix_count == 1)
        .expect("authenticated forwarded class");
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.fq_name()
    ));
    for provenance in [
        IrCtorParameterProvenance::Capture,
        IrCtorParameterProvenance::EnclosingInstance,
        IrCtorParameterProvenance::Continuation,
        IrCtorParameterProvenance::ContinuationDispatchReceiver,
        IrCtorParameterProvenance::ScriptReceiver { ordinal: 0 },
    ] {
        let mut class = original.clone();
        class.ctor_args[0].provenance = provenance;
        assert_eq!(check_class(&class), expected, "{provenance:?}");
    }
    let mut missing_role = original.clone();
    missing_role.ctor_args[0].anonymous_super_forward = None;
    assert_eq!(check_class(&missing_role), expected);
    for ordinal in [0, 2] {
        let mut wrong_ordinal = original.clone();
        wrong_ordinal.ctor_args[0].anonymous_super_forward = Some(ordinal);
        assert_eq!(check_class(&wrong_ordinal), expected);
    }
    let mut captured = original.clone();
    captured.ctor_args[0].capture = Some(IrConstructorCapture {
        source_name: "captured".into(),
        receiver: None,
        crossinline_parameter: None,
        inlined: false,
        shared_cell: false,
    });
    assert_eq!(check_class(&captured), expected);
    let mut stored = original.clone();
    stored.ctor_args[0].is_field = true;
    stored.ctor_args[0].field_index = Some(0);
    assert_eq!(check_class(&stored), expected);
    let mut field_slot = original.clone();
    field_slot.ctor_args[0].field_index = Some(0);
    assert_eq!(check_class(&field_slot), expected);
    let mut inner = original.clone();
    inner.is_inner_class = true;
    inner.ctor_args[0].provenance = IrCtorParameterProvenance::EnclosingInstance;
    assert_eq!(check_class(&inner), Ok(()));
    let mut missing_parameter = original;
    missing_parameter.ctor_args.clear();
    assert_eq!(check_class(&missing_parameter), expected);
}

fn capture_transport() -> (IrFile, ClassId, u32) {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/retainedLexicalValueIdentity.kt"),
        "RetainedLexicalValueIdentity",
    );
    let (class, parameter) = ir
        .classes
        .iter()
        .enumerate()
        .find_map(|(class, declaration)| {
            declaration
                .ctor_args
                .iter()
                .position(|argument| argument.capture.is_some())
                .map(|parameter| (class as ClassId, parameter as u32))
        })
        .expect("the real source has a captured value");
    assert_eq!(check_supported(&ir, class), Ok(()));
    (ir, class, parameter)
}

fn copy_transport(ir: &IrFile) -> IrFile {
    let mut copy = IrFile::default();
    copy.classes.extend(ir.classes.iter().cloned());
    copy.shared_class_capture_fields.extend(
        ir.shared_class_capture_fields
            .iter()
            .map(|(key, value)| (*key, *value)),
    );
    copy.shared_super_capture_parameters.extend(
        ir.shared_super_capture_parameters
            .iter()
            .map(|(key, value)| (*key, *value)),
    );
    copy.shared_secondary_super_capture_parameters.extend(
        ir.shared_secondary_super_capture_parameters
            .iter()
            .map(|(key, value)| (*key, *value)),
    );
    copy.checked_classifier_classes.extend(
        ir.checked_classifier_classes
            .iter()
            .map(|(declaration, class)| (*declaration, *class)),
    );
    copy.checked_enum_entry_classes.extend(
        ir.checked_enum_entry_classes
            .iter()
            .map(|(declaration, class)| (*declaration, *class)),
    );
    copy.checked_enum_entry_bodies.extend(
        ir.checked_enum_entry_bodies
            .iter()
            .map(|(declaration, body)| (*declaration, body.clone())),
    );
    copy.class_capture_identities.extend(
        ir.class_capture_identities
            .iter()
            .map(|(key, value)| (*key, *value)),
    );
    copy
}

#[test]
fn incomplete_or_shared_capture_transport_is_rejected_without_panicking() {
    type Mutation = fn(&mut IrFile, ClassId, u32);
    let mutations: &[(&str, Mutation)] = &[
        ("missing capture payload", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].capture = None
        }),
        ("receiver capture", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize]
                .capture
                .as_mut()
                .unwrap()
                .receiver = Some(IrCapturedReceiver::Lambda(None))
        }),
        ("wrong provenance", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].provenance =
                IrCtorParameterProvenance::Value
        }),
        ("not stored", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].is_field = false
        }),
        ("fieldless", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].field_index = None
        }),
        ("unknown field", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].field_index = Some(u32::MAX)
        }),
        ("wrong storage type", |ir, id, p| {
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.classes[id as usize].fields[field as usize].ty = Ty::Int;
        }),
        ("mutable storage", |ir, id, p| {
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.classes[id as usize].fields[field as usize].flags = ir.classes[id as usize].fields
                [field as usize]
                .flags
                .with_is_final(false);
        }),
        ("missing pre-super store", |ir, id, _| {
            ir.classes[id as usize].pre_super_param_fields.clear()
        }),
        ("duplicate pre-super store", |ir, id, p| {
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.classes[id as usize]
                .pre_super_param_fields
                .push((p, field));
        }),
        ("wrong pre-super source", |ir, id, p| {
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.classes[id as usize].pre_super_param_fields = vec![(p + 1, field)];
        }),
        ("ambiguous field parameter", |ir, id, p| {
            let duplicate = ir.classes[id as usize].ctor_args[p as usize].clone();
            ir.classes[id as usize].ctor_args.push(duplicate);
        }),
        ("shared capture field", |ir, id, p| {
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.shared_class_capture_fields
                .insert((id, field), Ty::ty_param("Marked", Ty::obj("kotlin/Any")));
        }),
        ("shared superclass edge", |ir, id, _| {
            ir.shared_super_capture_parameters
                .insert((id, 0), Ty::String);
        }),
        ("shared secondary superclass edge", |ir, id, _| {
            ir.shared_secondary_super_capture_parameters
                .insert((id, 0, 0), Ty::String);
        }),
        ("mixed forward role", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].anonymous_super_forward = Some(1)
        }),
        ("identity registry mismatch", |ir, id, p| {
            ir.class_capture_identities
                .insert((id, p), ClassCaptureIdentity::Receiver(7));
        }),
        ("receiver identity", |ir, id, p| {
            ir.classes[id as usize].ctor_args[p as usize].capture_identity =
                Some(ClassCaptureIdentity::Receiver(7));
            ir.class_capture_identities
                .insert((id, p), ClassCaptureIdentity::Receiver(7));
        }),
        ("truncated prefix", |ir, id, _| {
            ir.classes[id as usize].constructor_prefix_count = u32::MAX
        }),
        ("inner flag cannot admit receiver captures", |ir, id, p| {
            ir.classes[id as usize].is_inner_class = true;
            ir.classes[id as usize].ctor_args[p as usize]
                .capture
                .as_mut()
                .unwrap()
                .receiver = Some(IrCapturedReceiver::Lambda(None));
        }),
        ("inner flag cannot admit shared holders", |ir, id, p| {
            ir.classes[id as usize].is_inner_class = true;
            let field = ir.classes[id as usize].ctor_args[p as usize]
                .field_index
                .unwrap();
            ir.shared_class_capture_fields
                .insert((id, field), Ty::ty_param("Marked", Ty::obj("kotlin/Any")));
        }),
    ];
    let (original, class, parameter) = capture_transport();
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for (label, mutate) in mutations {
        let mut ir = copy_transport(&original);
        mutate(&mut ir, class, parameter);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
}

#[test]
fn optional_and_upstream_capture_identities_are_separate_from_physical_fields() {
    let (mut ir, class, parameter) = capture_transport();
    ir.classes[class as usize].ctor_args[parameter as usize].capture_identity = None;
    ir.class_capture_identities.remove(&(class, parameter));
    assert_eq!(check_supported(&ir, class), Ok(()));
    let upstream = ClassCaptureIdentity::Value {
        owner: type_name("Upstream"),
        binding: 42,
    };
    ir.classes[class as usize].ctor_args[parameter as usize].capture_identity = Some(upstream);
    ir.class_capture_identities
        .insert((class, parameter), upstream);
    assert_eq!(check_supported(&ir, class), Ok(()));
}

#[test]
fn forwarded_ordinals_ignore_preceding_capture_parameters() {
    let mut ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/storedClassCapturePrefixes.kt"),
        "StoredClassCapturePrefixes",
    );
    let (class, parameter) = ir
        .classes
        .iter()
        .enumerate()
        .find_map(|(id, class)| {
            let capture = class
                .ctor_args
                .iter()
                .position(|argument| argument.capture.is_some())?;
            let forward = class
                .ctor_args
                .iter()
                .position(|argument| argument.anonymous_super_forward.is_some())?;
            (capture < forward).then_some((id as ClassId, forward))
        })
        .expect("real source combines capture and forwarded operands");
    assert_eq!(
        ir.classes[class as usize].ctor_args[parameter].anonymous_super_forward,
        Some(1)
    );
    assert_eq!(check_supported(&ir, class), Ok(()));
    ir.classes[class as usize].ctor_args[parameter].anonymous_super_forward =
        Some(parameter as u32 + 1);
    assert_eq!(
        check_supported(&ir, class),
        Err(format!(
            "a class capturing its surroundings (`{}`)",
            ir.classes[class as usize].fq_name()
        ))
    );
}

fn enclosing_capture_slots(ir: &IrFile) -> Vec<(ClassId, u32)> {
    ir.classes
        .iter()
        .enumerate()
        .flat_map(|(class, declaration)| {
            declaration
                .ctor_args
                .iter()
                .enumerate()
                .filter(|(_, argument)| {
                    matches!(
                        argument
                            .capture
                            .as_ref()
                            .and_then(|capture| capture.receiver.as_ref()),
                        Some(IrCapturedReceiver::Enclosing { .. })
                    )
                })
                .map(move |(parameter, _)| (class as ClassId, parameter as u32))
        })
        .collect()
}

fn named_enclosing_receiver_classes() -> IrFile {
    krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        r#"
class ReceiverOwner(private val text: String) {
    fun source(): String = text
    fun read(): String {
        class InitializerOnly {
            val initial = source()
            fun read(): String = initial
        }
        class Retained {
            fun read(): String = source()
        }
        return InitializerOnly().read() + Retained().read()
    }
}
fun box(): String = ReceiverOwner("O").read()
"#,
        "NamedEnclosingReceiverTransport",
    )
}

fn stored_enclosing_receiver() -> (IrFile, ClassId, u32) {
    let ir = named_enclosing_receiver_classes();
    let captured = enclosing_capture_slots(&ir);
    assert_eq!(
        captured.len(),
        2,
        "both complete local declarations capture the receiver"
    );
    for &(class, _) in &captured {
        assert_eq!(check_supported(&ir, class), Ok(()));
    }
    let (class, parameter) = captured
        .into_iter()
        .find(|&(class, parameter)| {
            ir.classes[class as usize].ctor_args[parameter as usize].is_field
        })
        .expect("the member-retained receiver is stored");
    (ir, class, parameter)
}

#[test]
fn whole_receiver_lifetime_classes_keep_selected_enclosing_capture_transport() {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/ReceiverLifetimeContrast.kt"),
        "ReceiverLifetimeContrast",
    );
    let captures = enclosing_capture_slots(&ir);
    assert_eq!(
        captures.len(),
        5,
        "all five complete source factories remain covered"
    );
    for (class, parameter) in captures {
        let argument = &ir.classes[class as usize].ctor_args[parameter as usize];
        assert!(argument.capture_identity.is_some());
        assert_eq!(
            argument.capture_identity,
            ir.class_capture_identities
                .get(&(class, parameter))
                .copied()
        );
        assert_eq!(
            check_supported(&ir, class),
            Ok(()),
            "{}: ctor_args={:?}; fields={:?}; pre_super={:?}; selected_classifier_owners={:?}; selected_enum_entry_owners={:?}; capture_identities={:?}",
            ir.classes[class as usize].fq_name(),
            ir.classes[class as usize].ctor_args,
            ir.classes[class as usize].fields,
            ir.classes[class as usize].pre_super_param_fields,
            ir.checked_classifier_classes,
            ir.checked_enum_entry_classes,
            ir.class_capture_identities
        );
    }
}

#[test]
fn enclosing_receiver_owner_type_and_identity_must_agree() {
    type Mutation = fn(&mut IrFile, ClassId, u32);
    let mutations: &[(&str, Mutation)] = &[
        ("missing selected owner", |ir, class, parameter| {
            let Some(IrCapturedReceiver::Enclosing { owner, .. }) = ir.classes[class as usize]
                .ctor_args[parameter as usize]
                .capture
                .as_mut()
                .unwrap()
                .receiver
                .as_mut()
            else {
                panic!("source enclosing capture")
            };
            *owner = None;
        }),
        ("missing declaration map", |ir, _, _| {
            ir.checked_classifier_classes.clear()
        }),
        ("wrong declaring class", |ir, class, parameter| {
            let Some(IrCapturedReceiver::Enclosing {
                owner: Some(owner), ..
            }) = ir.classes[class as usize].ctor_args[parameter as usize]
                .capture
                .as_ref()
                .unwrap()
                .receiver
                .as_ref()
            else {
                panic!("source enclosing capture")
            };
            ir.checked_classifier_classes
                .insert(owner.declaration, class);
        }),
        ("ambiguous declaring class", |ir, class, parameter| {
            let Some(IrCapturedReceiver::Enclosing {
                owner: Some(owner), ..
            }) = ir.classes[class as usize].ctor_args[parameter as usize]
                .capture
                .as_ref()
                .unwrap()
                .receiver
                .as_ref()
            else {
                panic!("source enclosing capture")
            };
            let declaration = owner.declaration;
            let selected = ir.checked_classifier_classes[&declaration];
            let other = *ir
                .checked_classifier_classes
                .keys()
                .find(|&&other| other != declaration)
                .unwrap();
            ir.checked_classifier_classes.insert(other, selected);
        }),
        ("wrong owner role", |ir, class, parameter| {
            let Some(IrCapturedReceiver::Enclosing {
                owner: Some(owner), ..
            }) = ir.classes[class as usize].ctor_args[parameter as usize]
                .capture
                .as_mut()
                .unwrap()
                .receiver
                .as_mut()
            else {
                panic!("source enclosing capture")
            };
            owner.kind = krusty::fir::EnclosingInstanceKind::EnumEntry;
        }),
        ("wrong semantic capture type", |ir, class, parameter| {
            ir.classes[class as usize].ctor_args[parameter as usize].ty = Ty::Int;
        }),
        ("missing closure identity", |ir, class, parameter| {
            ir.classes[class as usize].ctor_args[parameter as usize].capture_identity = None;
            ir.class_capture_identities.remove(&(class, parameter));
        }),
        ("missing registry identity", |ir, class, parameter| {
            ir.class_capture_identities.remove(&(class, parameter));
        }),
        ("mismatched registry identity", |ir, class, parameter| {
            ir.class_capture_identities.insert(
                (class, parameter),
                ClassCaptureIdentity::Value {
                    owner: ir.classes[class as usize].fq_name_id(),
                    binding: u32::MAX,
                },
            );
        }),
    ];
    let (original, class, parameter) = stored_enclosing_receiver();
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for (label, mutate) in mutations {
        let mut ir = copy_transport(&original);
        mutate(&mut ir, class, parameter);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
    assert_eq!(check_supported(&original, class), Ok(()));
}

#[test]
fn non_enclosing_receiver_profiles_remain_unsupported() {
    let (original, class, parameter) = stored_enclosing_receiver();
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for receiver in [
        IrCapturedReceiver::Lambda(None),
        IrCapturedReceiver::Callable {
            label: "callable".into(),
            owner: krusty::fir::CapturedCallableOwner::LocalFunction,
        },
        IrCapturedReceiver::Context {
            kind: krusty::types::CapturedContextKind::LegacyReceiver,
            types: vec![Ty::String].into_boxed_slice(),
            index: 0,
        },
    ] {
        let mut ir = copy_transport(&original);
        ir.classes[class as usize].ctor_args[parameter as usize]
            .capture
            .as_mut()
            .unwrap()
            .receiver = Some(receiver);
        assert_eq!(check_supported(&ir, class), expected);
    }
}

#[test]
fn proven_context_lambda_and_callable_receivers_are_ordinary_references() {
    let (original, class, parameter) = stored_enclosing_receiver();
    let declared = original.classes[class as usize].ctor_args[parameter as usize].ty;
    let identity = ClassCaptureIdentity::Receiver(0);
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    let install = |ir: &mut IrFile, receiver: IrCapturedReceiver| {
        let argument = &mut ir.classes[class as usize].ctor_args[parameter as usize];
        argument.capture.as_mut().unwrap().receiver = Some(receiver);
        argument.capture_identity = Some(identity);
        ir.class_capture_identities
            .insert((class, parameter), identity);
    };

    let mut context = copy_transport(&original);
    install(
        &mut context,
        IrCapturedReceiver::Context {
            kind: krusty::types::CapturedContextKind::Anonymous,
            types: vec![declared].into_boxed_slice(),
            index: 0,
        },
    );
    assert_eq!(check_supported(&context, class), Ok(()));

    let mut wrong_type = copy_transport(&context);
    let IrCapturedReceiver::Context { types, .. } = wrong_type.classes[class as usize].ctor_args
        [parameter as usize]
        .capture
        .as_mut()
        .unwrap()
        .receiver
        .as_mut()
        .unwrap()
    else {
        panic!("context receiver");
    };
    types[0] = Ty::Int;
    assert_eq!(check_supported(&wrong_type, class), expected);

    let mut wrong_index = copy_transport(&context);
    let IrCapturedReceiver::Context { index, .. } = wrong_index.classes[class as usize].ctor_args
        [parameter as usize]
        .capture
        .as_mut()
        .unwrap()
        .receiver
        .as_mut()
        .unwrap()
    else {
        panic!("context receiver");
    };
    *index = 1;
    assert_eq!(check_supported(&wrong_index, class), expected);

    let mut lambda = copy_transport(&original);
    install(&mut lambda, IrCapturedReceiver::Lambda(Some("with".into())));
    assert_eq!(check_supported(&lambda, class), Ok(()));

    let mut scalar = copy_transport(&lambda);
    let field = scalar.classes[class as usize].ctor_args[parameter as usize]
        .field_index
        .unwrap();
    scalar.classes[class as usize].ctor_args[parameter as usize].ty = Ty::Unit;
    scalar.classes[class as usize].fields[field as usize].ty = Ty::Unit;
    assert_eq!(check_supported(&scalar, class), expected);

    // The extension receiver of the capturing declaration itself is that declaration's own
    // object parameter, with or without a receiver identity; a local function's is not.
    let mut callable = copy_transport(&original);
    install(
        &mut callable,
        IrCapturedReceiver::Callable {
            label: "callable".into(),
            owner: krusty::fir::CapturedCallableOwner::Declaration,
        },
    );
    assert_eq!(check_supported(&callable, class), Ok(()));

    // A support unit's class has no checked identity on the parameter or in the registry.
    let mut unchecked = copy_transport(&callable);
    unchecked.classes[class as usize].ctor_args[parameter as usize].capture_identity = None;
    unchecked
        .class_capture_identities
        .remove(&(class, parameter));
    assert_eq!(check_supported(&unchecked, class), Ok(()));

    // A support unit's `suspend () -> T` extension receiver is a function value, an ordinary
    // reference of the same kind as an object.
    let mut function_value = copy_transport(&unchecked);
    let function = Ty::fun(Vec::new(), Ty::String);
    let field = function_value.classes[class as usize].ctor_args[parameter as usize]
        .field_index
        .unwrap();
    function_value.classes[class as usize].ctor_args[parameter as usize].ty = function;
    function_value.classes[class as usize].fields[field as usize].ty = function;
    assert_eq!(check_supported(&function_value, class), Ok(()));

    // A generic extension's `this@f` of type `T : Any` is an erased reference too.
    let mut type_parameter = copy_transport(&unchecked);
    let bound = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let field = type_parameter.classes[class as usize].ctor_args[parameter as usize]
        .field_index
        .unwrap();
    type_parameter.classes[class as usize].ctor_args[parameter as usize].ty = bound;
    type_parameter.classes[class as usize].fields[field as usize].ty = bound;
    assert_eq!(check_supported(&type_parameter, class), Ok(()));

    // A type parameter bounded by a scalar class is still an erased reference field, boxed and
    // read at the scalar where it is used.
    let mut scalar_bounded = copy_transport(&unchecked);
    let owner = scalar_bounded.add_fun(krusty::ir::IrFunction {
        name: "boxed".to_owned(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    let parameter_declaration = krusty::ir::IrTypeParameter {
        name: "S".to_owned(),
        semantic_name: "S".to_owned(),
        erased_upper_bound: krusty::ir::erased_upper_bound(&[(Ty::Int, false)]),
        bounds: vec![(Ty::Int, false)],
        variance: krusty::types::TypeVariance::Invariant,
        reified: false,
        captured_from_enclosing: false,
    };
    let bounded = parameter_declaration.ty();
    scalar_bounded.signatures.insert(
        owner,
        krusty::ir::IrGenericSig {
            type_params: vec![parameter_declaration],
            params: Vec::new(),
            ret: None,
            supers: Vec::new(),
        },
    );
    let field = scalar_bounded.classes[class as usize].ctor_args[parameter as usize]
        .field_index
        .unwrap();
    scalar_bounded.classes[class as usize].ctor_args[parameter as usize].ty = bounded;
    scalar_bounded.classes[class as usize].fields[field as usize].ty = bounded;
    assert_eq!(check_supported(&scalar_bounded, class), Ok(()));

    let mut unregistered = copy_transport(&callable);
    unregistered
        .class_capture_identities
        .remove(&(class, parameter));
    assert_eq!(check_supported(&unregistered, class), expected);

    let mut scalar = copy_transport(&callable);
    let field = scalar.classes[class as usize].ctor_args[parameter as usize]
        .field_index
        .unwrap();
    scalar.classes[class as usize].ctor_args[parameter as usize].ty = Ty::Unit;
    scalar.classes[class as usize].fields[field as usize].ty = Ty::Unit;
    assert_eq!(check_supported(&scalar, class), expected);
}

#[test]
fn enclosing_receivers_stay_stored_for_initializer_and_member_reads() {
    let ir = named_enclosing_receiver_classes();
    let captures = enclosing_capture_slots(&ir);
    assert_eq!(captures.len(), 2);
    let mut profiles = [0, 0];
    for (class, parameter) in captures {
        assert_eq!(check_supported(&ir, class), Ok(()));
        let argument = &ir.classes[class as usize].ctor_args[parameter as usize];
        profiles[usize::from(argument.is_field)] += 1;
        let expected = Err(format!(
            "a class capturing its surroundings (`{}`)",
            ir.classes[class as usize].fq_name()
        ));
        if let Some(field) = argument.field_index {
            assert!(argument.is_field);
            assert_eq!(
                ir.classes[class as usize].pre_super_param_fields,
                vec![(parameter, field)]
            );
            for shared in 0..3 {
                let mut copy = copy_transport(&ir);
                match shared {
                    0 => {
                        copy.shared_class_capture_fields.insert(
                            (class, field),
                            Ty::ty_param("Marked", Ty::obj("kotlin/Any")),
                        );
                    }
                    1 => {
                        copy.shared_super_capture_parameters
                            .insert((class, parameter), argument.ty);
                    }
                    _ => {
                        copy.shared_secondary_super_capture_parameters
                            .insert((class, 0, parameter), argument.ty);
                    }
                }
                assert_eq!(check_supported(&copy, class), expected);
            }
            for duplicate in [false, true] {
                let mut copy = copy_transport(&ir);
                if duplicate {
                    copy.classes[class as usize]
                        .pre_super_param_fields
                        .push((parameter, field));
                } else {
                    copy.classes[class as usize].pre_super_param_fields.clear();
                }
                assert_eq!(check_supported(&copy, class), expected);
            }
        } else {
            assert!(!argument.is_field);
            assert!(ir.classes[class as usize].pre_super_param_fields.is_empty());
            let mut copy = copy_transport(&ir);
            copy.classes[class as usize]
                .pre_super_param_fields
                .push((parameter, 0));
            assert_eq!(check_supported(&copy, class), expected);
        }
        let mut copy = copy_transport(&ir);
        copy.classes[class as usize].ctor_args[parameter as usize].anonymous_super_forward =
            Some(1);
        assert_eq!(check_supported(&copy, class), expected);
    }
    assert_eq!(
        profiles,
        [0, 2],
        "direct enclosing receivers retain storage even for initializer-only uses"
    );
}

fn interface_delegate_transport() -> (IrFile, ClassId, u32, u32) {
    let ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        include_str!("../../../../../tests/box_regressions/anonymousInterfaceDelegateOperands.kt"),
        "AnonymousInterfaceDelegateOperands",
    );
    let operands = ir
        .classes
        .iter()
        .enumerate()
        .flat_map(|(class, declaration)| {
            declaration
                .ctor_args
                .iter()
                .enumerate()
                .filter_map(move |(parameter, argument)| match argument.provenance {
                    IrCtorParameterProvenance::InterfaceDelegate { field, .. } => {
                        Some((class as ClassId, parameter as u32, field))
                    }
                    _ => None,
                })
        })
        .collect::<Vec<_>>();
    assert_eq!(
        operands.len(),
        4,
        "all four complete anonymous delegate constructions"
    );
    for &(class, _, _) in &operands {
        assert_eq!(check_supported(&ir, class), Ok(()));
    }
    let result = operands[0];
    (ir, result.0, result.1, result.2)
}

#[test]
fn declared_interface_operand_matches_its_single_explicit_initializer_and_forwarder() {
    let (mut ir, class, parameter, field) = interface_delegate_transport();
    let mut pending = vec![ir.classes[class as usize]
        .init_body
        .expect("delegate initializer")];
    let mut stores = Vec::new();
    while let Some(expression) = pending.pop() {
        if let krusty::ir::IrExpr::SetField {
            receiver,
            class: owner,
            index,
            value,
        } = ir.expr(expression)
        {
            if *owner == class && *index == field {
                assert!(matches!(
                    ir.expr(*receiver),
                    krusty::ir::IrExpr::GetValue(0)
                ));
                assert!(
                    matches!(ir.expr(*value), krusty::ir::IrExpr::GetValue(slot) if *slot == parameter + 1)
                );
                stores.push(expression);
            }
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    assert_eq!(
        stores.len(),
        1,
        "the producer records one exact operand-to-field store"
    );
    let mut forwarder_fields = Vec::new();
    for &method in &ir.classes[class as usize].methods {
        if !ir.interface_delegation_forwarders.contains(&method) {
            continue;
        }
        let mut pending = vec![ir.functions[method as usize]
            .body
            .expect("selected forwarder")];
        while let Some(expression) = pending.pop() {
            if let krusty::ir::IrExpr::GetField {
                class: owner,
                index,
                ..
            } = ir.expr(expression)
            {
                forwarder_fields.push((*owner, *index));
            }
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
    }
    assert_eq!(
        forwarder_fields,
        vec![(class, field)],
        "the complete selected interface member reaches that same delegate"
    );
    let IrCtorParameterProvenance::InterfaceDelegate {
        interface,
        field: selected_field,
    } = ir.classes[class as usize].ctor_args[parameter as usize].provenance
    else {
        panic!("selected interface operand")
    };
    let interface_name = interface
        .obj_internal()
        .expect("declared applied interface");
    let renamed = type_name("RenamedReading");
    let mut names = krusty::fx_hash::HashMap::default();
    names.insert(interface_name, renamed);
    ir.remap_classifier_identities(&names);
    assert_eq!(
        ir.classes[class as usize].ctor_args[parameter as usize].provenance,
        IrCtorParameterProvenance::InterfaceDelegate {
            interface: Ty::obj_name(renamed),
            field: selected_field
        }
    );
    assert_eq!(
        check_supported(&ir, class),
        Ok(()),
        "the role's interface follows the same typed name remap"
    );
}

#[test]
fn interface_delegate_prefix_requires_positive_role_and_unique_typed_storage() {
    type Mutation = fn(&mut IrFile, ClassId, u32, u32);
    let mutations: &[(&str, Mutation)] = &[
        ("unproven ordinary Value", |ir, class, parameter, _| {
            ir.classes[class as usize].ctor_args[parameter as usize].provenance =
                IrCtorParameterProvenance::Value;
        }),
        ("unknown target field", |ir, class, parameter, _| {
            let IrCtorParameterProvenance::InterfaceDelegate { field, .. } =
                &mut ir.classes[class as usize].ctor_args[parameter as usize].provenance
            else {
                panic!("interface operand")
            };
            *field = u32::MAX;
        }),
        ("unrelated applied interface", |ir, class, parameter, _| {
            let IrCtorParameterProvenance::InterfaceDelegate { interface, .. } =
                &mut ir.classes[class as usize].ctor_args[parameter as usize].provenance
            else {
                panic!("interface operand")
            };
            *interface = Ty::String;
        }),
        (
            "same classifier with different applied arguments",
            |ir, class, parameter, _| {
                let IrCtorParameterProvenance::InterfaceDelegate { interface, .. } =
                    &mut ir.classes[class as usize].ctor_args[parameter as usize].provenance
                else {
                    panic!("interface operand")
                };
                let name = interface
                    .obj_internal()
                    .expect("same declared interface classifier");
                *interface = Ty::obj_args_name(name, &[Ty::String]);
                assert!(
                    ir.classes[class as usize].interfaces.contains_name(name),
                    "raw classifier membership alone would admit this malformed application"
                );
            },
        ),
        ("duplicate field owner", |ir, class, parameter, _| {
            let argument = ir.classes[class as usize].ctor_args[parameter as usize].clone();
            ir.classes[class as usize].ctor_args.push(argument);
        }),
        ("mutable storage", |ir, class, _, field| {
            ir.classes[class as usize].fields[field as usize].flags = ir.classes[class as usize]
                .fields[field as usize]
                .flags
                .with_is_final(false);
        }),
        ("wrong stored type", |ir, class, _, field| {
            ir.classes[class as usize].fields[field as usize].ty = Ty::Int;
        }),
        (
            "forwarded-super role mixed in",
            |ir, class, parameter, _| {
                ir.classes[class as usize].ctor_args[parameter as usize].anonymous_super_forward =
                    Some(1);
            },
        ),
        ("capture identity mixed in", |ir, class, parameter, _| {
            let identity = ClassCaptureIdentity::Receiver(0);
            ir.classes[class as usize].ctor_args[parameter as usize].capture_identity =
                Some(identity);
            ir.class_capture_identities
                .insert((class, parameter), identity);
        }),
        (
            "constructor-property storage mixed in",
            |ir, class, parameter, field| {
                let argument = &mut ir.classes[class as usize].ctor_args[parameter as usize];
                argument.is_field = true;
                argument.field_index = Some(field);
            },
        ),
        ("second pre-super store", |ir, class, parameter, field| {
            ir.classes[class as usize]
                .pre_super_param_fields
                .push((parameter, field));
        }),
        ("shared holder", |ir, class, _, field| {
            ir.shared_class_capture_fields.insert(
                (class, field),
                Ty::ty_param("Marked", Ty::obj("kotlin/Any")),
            );
        }),
    ];
    let (original, class, parameter, field) = interface_delegate_transport();
    let expected = Err(format!(
        "a class capturing its surroundings (`{}`)",
        original.classes[class as usize].fq_name()
    ));
    for (label, mutate) in mutations {
        let mut ir = copy_transport(&original);
        mutate(&mut ir, class, parameter, field);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
    assert_eq!(check_supported(&original, class), Ok(()));
}

/// A state machine's frame is no closure: it has no constructor prefix. It may keep a shared
/// holder in a field its own code fills, or one an ordinary constructor parameter stores. Any
/// other transport of a holder into such a field still declines.
#[test]
fn a_frame_keeps_shared_holders_it_fills_or_its_parameters_store() {
    let element = Ty::Int;
    let frame = || {
        let mut ir = IrFile::default();
        let mut class = IrClass::synthetic(type_name("p/Frame"));
        class.fields = vec![
            krusty::ir::IrField::new("$frame$1".to_string(), element),
            krusty::ir::IrField::new("$frame$0".to_string(), element),
        ];
        class.ctor_param_count = 1;
        class.ctor_args = vec![krusty::ir::IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: element,
            declared_ty: Some(element),
            is_field: true,
            field_index: Some(1),
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: IrCtorParameterProvenance::Value,
            capture_identity: None,
        }];
        let class = ir.add_class(class);
        ir.shared_class_capture_fields.insert((class, 0), element);
        ir.shared_class_capture_fields.insert((class, 1), element);
        (ir, class)
    };
    let (ir, class) = frame();
    assert_eq!(check_supported(&ir, class), Ok(()));

    type Mutation = fn(&mut IrFile, ClassId);
    let mutations: &[(&str, Mutation)] = &[
        ("parameter of another type", |ir, id| {
            ir.classes[id as usize].ctor_args[0].ty = Ty::Long
        }),
        ("field of another type", |ir, id| {
            ir.classes[id as usize].fields[0].ty = Ty::Long
        }),
        ("two parameters store the field", |ir, id| {
            let duplicate = ir.classes[id as usize].ctor_args[0].clone();
            ir.classes[id as usize].ctor_args.push(duplicate);
        }),
        ("capture outside a prefix", |ir, id| {
            ir.classes[id as usize].ctor_args[0].provenance = IrCtorParameterProvenance::Capture
        }),
        ("pre-super store", |ir, id| {
            ir.classes[id as usize].pre_super_param_fields.push((0, 1))
        }),
    ];
    let expected = Err("a class capturing its surroundings (`p/Frame`)".to_string());
    for (label, mutate) in mutations {
        let (mut ir, class) = frame();
        mutate(&mut ir, class);
        assert_eq!(check_supported(&ir, class), expected, "{label}");
    }
}

#[test]
fn a_function_supertype_requires_its_exact_checked_invoke_edge() {
    let mut ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        "class Renderer : (Int) -> String { override fun invoke(value: Int): String = value.toString() }",
        "FunctionClassLayout",
    );
    let class = ir
        .classes
        .iter()
        .position(|class| class.fq_name == type_name("Renderer"))
        .unwrap() as ClassId;
    assert_eq!(check_supported(&ir, class), Ok(()));
    let owner = ir.classes[class as usize].fq_name_id();
    let invoke_owner = ir.function_overrides[&owner][0].overridden_owner;
    let facts = FunctionOwnerRole {
        owner: invoke_owner,
        role: krusty::types::ClassifierRole::FunctionOfArity(1),
    };
    assert_eq!(
        super::check_function_invocation_support(&ir, &facts, class),
        Ok(())
    );
    for edge in ir.function_overrides.get_mut(&owner).into_iter().flatten() {
        edge.overridden_semantic_role = None;
    }
    assert_eq!(
        super::check_function_invocation_support(&ir, &facts, class),
        Err(
            "a class implementing a function type without its checked invocation (`Renderer`)"
                .into()
        )
    );
}

#[test]
fn a_nominal_function_supertype_requires_its_provider_role_and_checked_invoke_edge() {
    let mut ir = krusty::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib(
        "class Renderer : Function1<Int, String> { override fun invoke(value: Int): String = value.toString() }",
        "FunctionClassLayout",
    );
    let class = ir
        .classes
        .iter()
        .position(|class| class.fq_name == type_name("Renderer"))
        .unwrap() as ClassId;
    let owner = ir.classes[class as usize].fq_name_id();
    let invoke_owner = ir.function_overrides[&owner][0].overridden_owner;
    let facts = FunctionOwnerRole {
        owner: invoke_owner,
        role: krusty::types::ClassifierRole::FunctionOfArity(1),
    };
    assert_eq!(
        super::check_function_invocation_support(&ir, &facts, class),
        Ok(())
    );
    assert_eq!(
        super::check_function_invocation_support(
            &ir,
            &FunctionOwnerRole {
                owner: invoke_owner,
                role: krusty::types::ClassifierRole::FunctionOfArity(2),
            },
            class,
        ),
        Err("a function classifier supertype without its checked invocation (`Renderer`)".into())
    );
    for edge in ir.function_overrides.get_mut(&owner).into_iter().flatten() {
        edge.overridden_semantic_role = None;
    }
    assert_eq!(
        super::check_function_invocation_support(&ir, &facts, class),
        Err("a function classifier supertype without its checked invocation (`Renderer`)".into())
    );
}

struct FunctionOwnerRole {
    owner: krusty::types::TypeName,
    role: krusty::types::ClassifierRole,
}

impl krusty::backend::BackendClassifierSource for FunctionOwnerRole {
    fn classifier(
        &self,
        classifier: krusty::types::TypeName,
    ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
        (classifier == self.owner).then(|| {
            std::sync::Arc::new(krusty::backend::BackendClassifierFact {
                runtime_exception: None,
                declaration_name: None,
                klib_identity: None,
                access: krusty::libraries::ClassifierAccess::Public,
                is_kotlin: true,
                mapped_builtin: false,
                source: false,
                outer_instance: None,
                kind: krusty::libraries::TypeKind::Interface,
                is_abstract: true,
                is_extensible: false,
                supertypes: Box::new([]),
                annotations: Box::new([]),
                own_type_parameter_count: 0,
                type_param_variances: Box::new([]),
                own_type_parameter_names: Box::default(),
                value_underlying: None,
                value_declaration: None,
                role: Some(self.role),
                companion: None,
                enum_entries_accessor: None,
                creator_field_type: None,
                annotation_constructor: None,
            })
        })
    }
}
