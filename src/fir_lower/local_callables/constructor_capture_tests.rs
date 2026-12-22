use super::*;

#[test]
fn constructor_prefix_capture_uses_the_selected_argument_role_and_name() {
    use crate::ir::{IrCapturedDeclaration, IrConstructorCapture, IrCtorParameterProvenance};

    let owner = crate::fir::DeclarationId::from_raw(11);
    let classifier = crate::types::type_name("Outer");
    let ty = crate::fir::ResolvedTy::new(Ty::obj_name(classifier)).unwrap();
    let mut class = crate::ir::IrClass::synthetic(crate::types::type_name("Original"));
    class.constructor_prefix_count = 3;
    let value = IrConstructorCapture {
        source_name: "callback".into(),
        receiver: None,
        crossinline_parameter: Some(0),
        inlined: false,
        shared_cell: false,
    };
    let receiver = IrConstructorCapture {
        source_name: "outer".into(),
        receiver: Some(crate::ir::IrCapturedReceiver::Enclosing {
            classifier,
            owner: None,
        }),
        crossinline_parameter: None,
        inlined: false,
        shared_cell: false,
    };
    for (provenance, capture, capture_identity) in [
        (
            IrCtorParameterProvenance::Capture,
            Some(value),
            Some(crate::fir::ClassCaptureIdentity::Value {
                owner: classifier,
                binding: 0,
            }),
        ),
        (
            IrCtorParameterProvenance::Capture,
            Some(receiver),
            Some(crate::fir::ClassCaptureIdentity::EnclosingClass(classifier)),
        ),
        (IrCtorParameterProvenance::Continuation, None, None),
    ] {
        class.ctor_args.push(crate::ir::IrCtorArg {
            name: None,
            context_kind: crate::types::ContextParameterKind::None,
            ty: ty.get(),
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture,
            provenance,
            capture_identity,
        });
    }
    let mut ir = crate::ir::IrFile::default();
    let class = ir.add_class(class);
    ir.checked_classifier_classes.insert(owner, class);
    let body = FirBody::new(crate::fir::BodyOwnerId::from_raw(99));
    let slots = HashMap::default();
    for (field, name, declaration) in [
        (0, Some("callback"), IrCapturedDeclaration::Parameter),
        (
            1,
            None,
            IrCapturedDeclaration::ConstructorReceiver {
                owner,
                parameter: 1,
            },
        ),
        (2, None, IrCapturedDeclaration::Parameter),
    ] {
        let capture = crate::fir::FirCapture {
            origin: crate::fir::OriginId::from_raw(0),
            enclosing_depth: 0,
            source: crate::fir::FirCaptureSource::ConstructorPrefix { owner, field },
            ty,
            shared_cell: false,
        };
        let declared = captured_declaration(&ir, &body, &slots, &capture).unwrap();
        assert_eq!(declared.name.as_deref(), name);
        assert_eq!(declared.declaration, declaration);
    }
}

#[test]
fn nested_recapture_preserves_original_constructor_declaration_key() {
    let owner = crate::fir::DeclarationId::from_raw(11);
    let source = crate::fir::FirCaptureSource::ConstructorPrefix { owner, field: 2 };
    let ty = crate::fir::ResolvedTy::new(Ty::obj("Outer")).unwrap();
    let original = crate::ir::IrCapturedDeclaration::ConstructorReceiver {
        owner,
        parameter: 2,
    };
    let slots = HashMap::from_iter([(
        (0, source),
        CaptureSlot {
            slot: 7,
            ty,
            shared_cell: false,
            direct_mutable: false,
            stable: true,
            crossinline_parameter: None,
            declared: CapturedDeclaration {
                name: None,
                declaration: original,
            },
        },
    )]);
    let body = FirBody::new(crate::fir::BodyOwnerId::from_raw(99));
    let capture = crate::fir::FirCapture {
        origin: crate::fir::OriginId::from_raw(0),
        enclosing_depth: 1,
        source,
        ty,
        shared_cell: false,
    };
    let declared = captured_declaration(&crate::ir::IrFile::default(), &body, &slots, &capture)
        .expect("recapture uses the existing authenticated slot, not body99's constructor");
    assert_eq!(declared.name, None);
    assert_eq!(declared.declaration, original);
}
