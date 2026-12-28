use super::*;

#[test]
fn initializer_lambdas_capture_the_constructor_operand() {
    for (modifier, parameter, result, stored) in [
        ("inline ", "crossinline ", "callback()()", false),
        ("inline ", "noinline ", "callback()()", false),
        ("", "", "callback()() + text(9)", true),
    ] {
        let source = format!(
            r#"
            interface Reader {{ fun read(): String }}
            {modifier}fun create({parameter}text: (Int) -> String): Reader = object : Reader {{
                private val callback: () -> (() -> String) = {{ {{ text(5) }} }}
                override fun read(): String = {result}
            }}
            "#
        );
        let (index, bodies) = if modifier.is_empty() {
            checked_streamed_bodies(&source)
        } else {
            retained_initializer_bodies(&source)
        };
        let maker = bodies
            .iter()
            .find(|body| {
                index.declaration_name(DeclarationId::from_raw(body.owner().raw()))
                    == Some("create")
            })
            .expect("one object construction body");
        let object = (0..maker.expression_count())
            .find_map(
                |raw| match &maker.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::AnonymousObject(object) => Some(object),
                    _ => None,
                },
            )
            .expect("the construction returns an anonymous object");
        let [capture] = object.captures.as_ref() else {
            panic!("the object constructor takes one lexical value");
        };
        assert_eq!(capture.stored, stored, "{source}");
        assert_eq!(
            capture.source,
            FirLocalClassCaptureSource::Value(maker.parameters()[0].value)
        );
        let initializer = bodies
            .iter()
            .find(|body| {
                let declaration = DeclarationId::from_raw(body.owner().raw());
                index.declaration_name(declaration) == Some("callback")
                    && index
                        .declaration_anchor(declaration)
                        .and_then(|anchor| anchor.owner)
                        == Some(object.declaration)
            })
            .expect("the object's callback initializer");
        let FirExprKind::Lambda { body: outer, .. } =
            &initializer.expr(root_expression(initializer)).unwrap().kind
        else {
            panic!("the initializer constructs the outer lambda");
        };
        let outer_result = outer
            .expr(root_expression(outer))
            .expect("the outer lambda body");
        let FirExprKind::Block {
            result: Some(returned),
            ..
        } = outer_result.kind
        else {
            panic!("the outer lambda returns its checked block result: {outer_result:?}");
        };
        let FirExprKind::Lambda { body: inner, .. } = &outer
            .expr(returned)
            .expect("the outer lambda's returned expression")
            .kind
        else {
            panic!("the outer lambda constructs the inner lambda");
        };
        for (enclosing_depth, body) in [(0, outer), (1, inner)] {
            let [capture] = body.captures() else {
                panic!("each lambda forwards one constructor capture");
            };
            assert_eq!(capture.enclosing_depth, enclosing_depth);
            assert_eq!(
                capture.source,
                crate::fir::FirCaptureSource::ConstructorPrefix {
                    owner: object.declaration,
                    field: 0,
                }
            );
            assert_eq!(body.implicit_receiver_captures(), []);
        }
    }
}

fn retained_initializer_bodies(source: &str) -> (ResolvedModuleIndex, Vec<FirBody>) {
    let input = crate::source::SourceInput::kotlin(source).with_file_stem("FirLocalCapture");
    let mut diagnostics = crate::diag::DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_streaming(
        &[input],
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let module = analysis
        .streamed
        .expect("Pass 1 retains the inline body")
        .module;
    let (index, inline_bodies, _, _) = module.into_parts();
    let retained = inline_bodies
        .retained_bodies_for_source(&index, crate::fir::SourceFileId::from_raw(0))
        .collect::<Vec<_>>();
    let [maker] = retained.as_slice() else {
        panic!("one inline maker and its nested declarations are retained");
    };
    let mut bodies = maker.inline_nested_declaration_bodies().to_vec();
    bodies.push((**maker).clone());
    (index, bodies)
}

#[test]
fn forwarded_nested_object_reads_the_actual_enclosing_capture_owner() {
    let source =
        include_str!("../../../../tests/box_regressions/captureStorageForwardedNestedObject.kt");
    let (index, bodies) = checked_streamed_bodies(source);
    let selected = |name| {
        bodies
            .iter()
            .filter(|body| {
                index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some(name)
            })
            .collect::<Vec<_>>()
    };
    let makers = selected("make");
    let [maker] = makers.as_slice() else {
        panic!("one enclosing construction body expected")
    };
    let outer = (0..maker.expression_count())
        .filter_map(
            |raw| match &maker.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::AnonymousObject(object) => Some(object),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    let [outer] = outer.as_slice() else {
        panic!("one enclosing anonymous object expected")
    };
    let [capture] = outer.captures.as_ref() else {
        panic!("one lexical capture expected")
    };
    assert!(
        capture.stored,
        "the later member invocation needs the enclosing field"
    );
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::Value(maker.parameters()[0].value)
    );
    let readers = selected("read");
    let [reader] = readers.as_slice() else {
        panic!("one later member body expected")
    };
    let nested = (0..reader.expression_count())
        .filter_map(
            |raw| match &reader.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::AnonymousObject(object) => Some(object),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(nested.len(), 2);
    let captures = nested
        .iter()
        .flat_map(|object| object.captures.iter())
        .collect::<Vec<_>>();
    let [capture] = captures.as_slice() else {
        panic!("only the callback stores the forwarded value")
    };
    assert!(capture.stored);
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::ClassStorage {
            owner: outer.declaration,
            enclosing_depth: 0,
            field: 0,
        }
    );
}

#[test]
fn anonymous_initializer_capture_uses_its_constructor_parameter_without_storage() {
    let (body, _) = checked_function_body(
        "fun create(value: Int): Any = object { val value: Int = value }",
        "create",
    );
    let object = (0..body.expression_count())
        .find_map(
            |raw| match &body.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::AnonymousObject(object) => Some(object),
                _ => None,
            },
        )
        .expect("anonymous constructor plan");
    let [capture] = object.captures.as_ref() else {
        panic!("one constructor capture expected: {:?}", object.captures)
    };
    assert!(!capture.stored);
    assert_eq!(capture.ty.get(), Ty::Int);
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::Value(body.parameters()[0].value)
    );
}

#[test]
fn anonymous_delegate_operands_follow_the_enclosing_construction_lifetime() {
    let source =
        include_str!("../../../../tests/box_regressions/interfaceDelegateCaptureLifetimes.kt");
    let (index, bodies) = checked_streamed_bodies(source);
    let mut constructor_owner = None;
    let mut later_owner = None;
    for (function, stored) in [("duringConstruction", false), ("afterConstruction", true)] {
        let selected = bodies
            .iter()
            .filter(|body| {
                index.declaration_name(DeclarationId::from_raw(body.owner().raw()))
                    == Some(function)
            })
            .collect::<Vec<_>>();
        let [body] = selected.as_slice() else {
            panic!("one checked body expected for {function}")
        };
        let objects = (0..body.expression_count())
            .filter_map(
                |raw| match &body.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::AnonymousObject(object) => Some(object),
                    _ => None,
                },
            )
            .collect::<Vec<_>>();
        let [object] = objects.as_slice() else {
            panic!("one outer constructor plan expected: {objects:?}")
        };
        let [capture] = object.captures.as_ref() else {
            panic!("one enclosing value expected: {:?}", object.captures)
        };
        assert_eq!(capture.stored, stored, "{function}: capture lifetime");
        assert_eq!(capture.ty.get(), Ty::obj("Reader"));
        assert_eq!(
            capture.source,
            FirLocalClassCaptureSource::Value(body.parameters()[0].value)
        );
        if stored {
            later_owner = Some(object.declaration);
        } else {
            constructor_owner = Some(object.declaration);
        }
    }
    let constructor_owner = constructor_owner.expect("initializer retains its constructor owner");
    let later_owner = later_owner.expect("later invocation retains the outer storage owner");
    // Each delegating object captures the value from its own lexical storage, and reads it
    // in its constructor from the parameter alone.
    let delegates = bodies
        .iter()
        .flat_map(|body| {
            (0..body.expression_count()).filter_map(move |raw| {
                let FirExprKind::AnonymousObject(object) =
                    &body.expr(FirExprId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                let owner = object.declaration;
                (owner != constructor_owner && owner != later_owner).then_some(object)
            })
        })
        .filter(|object| {
            index
                .classifier_header(object.declaration)
                .is_some_and(|header| header.interface_delegations.len() == 1)
        })
        .collect::<Vec<_>>();
    assert_eq!(delegates.len(), 2);
    let mut constructor_reads = 0;
    let mut stored_reads = 0;
    for object in delegates {
        let [capture] = object.captures.as_ref() else {
            panic!("the delegate operand is captured: {object:?}")
        };
        assert!(!capture.stored);
        match &capture.source {
            FirLocalClassCaptureSource::ConstructorCapture { owner, field, .. } => {
                assert_eq!((*owner, *field), (constructor_owner, 0));
                constructor_reads += 1;
            }
            FirLocalClassCaptureSource::ClassStorage { owner, field, .. } => {
                assert_eq!((*owner, *field), (later_owner, 0));
                stored_reads += 1;
            }
            other => panic!("delegate operand must retain its exact enclosing read: {other:?}"),
        }
    }
    assert_eq!((constructor_reads, stored_reads), (1, 1));
}

#[test]
fn initializer_function_value_reads_its_constructor_capture() {
    let (index, bodies) = checked_streamed_bodies(
        "fun create(read: String.() -> Int): Any = object { val result = \"word\".read() }",
    );
    let creators = bodies
        .iter()
        .filter(|body| {
            index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some("create")
        })
        .collect::<Vec<_>>();
    let [creator] = creators.as_slice() else {
        panic!("one constructor call body expected")
    };
    let objects = (0..creator.expression_count())
        .filter_map(
            |raw| match &creator.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::AnonymousObject(object) => Some(object),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    let [object] = objects.as_slice() else {
        panic!("one anonymous constructor expected")
    };
    let [capture] = object.captures.as_ref() else {
        panic!("one function-value capture expected")
    };
    assert!(!capture.stored);
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::Value(creator.parameters()[0].value)
    );
    let reads = bodies
        .iter()
        .flat_map(|body| {
            (0..body.expression_count()).filter_map(move |raw| {
                let FirExprKind::ConstructorCaptureRead {
                    owner, field, site, ..
                } = &body.expr(FirExprId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                (*owner == object.declaration).then_some((*field, *site))
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reads,
        [(0, crate::fir::FirConstructorCaptureSite::Parameter)]
    );
}

fn is_local_capture_subclass(index: &ResolvedModuleIndex, declaration: DeclarationId) -> bool {
    index
        .classifier_header(declaration)
        .and_then(|header| header.superclass)
        .and_then(|superclass| superclass.get().kotlin_class_internal())
        .and_then(|superclass| index.classifier_declaration(superclass))
        .is_some_and(|superclass| index.owns_local_capture_environment(superclass))
}

#[test]
fn constructor_capture_families_project_one_canonical_field_through_shadowed_calls() {
    let source =
        include_str!("../../../../tests/box_regressions/captureStorageConstructorFamilies.kt");
    let (index, bodies) = checked_streamed_bodies(source);
    let selected = |name| {
        let mut selected = bodies.iter().filter(|body| {
            index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some(name)
        });
        let body = selected.next().expect("one selected member body");
        assert!(selected.next().is_none());
        body
    };
    let check = selected("check");
    let captures = (0..check.statement_count())
        .filter_map(
            |raw| match &check.statement(FirStatementId::from_raw(raw as u32))?.kind {
                FirStatementKind::LocalDeclaration {
                    declaration,
                    captures,
                    ..
                } => Some((*declaration, captures)),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(captures.len(), 3);
    let mut identities = Vec::new();
    let mut a_owner = None;
    for (declaration, captures) in captures {
        let [capture] = captures.as_ref() else {
            panic!("each classifier stores exactly one resolved value: {captures:?}")
        };
        assert!(capture.stored);
        assert!(!capture.shared_cell);
        assert_eq!(capture.ty.get(), Ty::String);
        assert_eq!(
            capture.source,
            FirLocalClassCaptureSource::Value(check.parameters()[0].value)
        );
        let identity = capture.capture_identity.expect("canonical capture family");
        assert!(matches!(identity, ClassCaptureIdentity::Value { .. }));
        assert!(!identities.contains(&identity));
        identities.push(identity);
        if is_local_capture_subclass(&index, declaration) {
            assert!(
                a_owner.replace(declaration).is_none(),
                "one declared subclass"
            );
        }
    }
    let a_owner = a_owner.expect("declared subclass");
    let super_operands = bodies
        .iter()
        .filter(|body| {
            index
                .declaration_anchor(DeclarationId::from_raw(body.owner().raw()))
                .and_then(|anchor| anchor.owner)
                == Some(a_owner)
        })
        .flat_map(|body| {
            (0..body.statement_count()).filter_map(move |raw| {
                let FirStatementKind::ConstructorDelegation(call) =
                    &body.statement(FirStatementId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                call.external_capture_arguments
                    .as_deref()
                    .map(|arguments| (body, arguments))
            })
        })
        .collect::<Vec<_>>();
    let [(constructor, arguments)] = super_operands.as_slice() else {
        panic!("one explicit superclass projection: {super_operands:?}")
    };
    let [argument] = *arguments else {
        panic!("one superclass operand")
    };
    assert!(!argument.shared_cell_holder);
    assert_eq!(
        constructor
            .expr(argument.value)
            .expect("before-super capture operand")
            .kind,
        FirExprKind::ConstructorCaptureRead {
            owner: a_owner,
            field: 0,
            shared_cell: false,
            site: crate::fir::FirConstructorCaptureSite::Parameter
        }
    );
    let own = selected("own");
    let reads = (0..own.expression_count())
        .filter_map(
            |raw| match &own.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::ClassStorageRead { owner, field } => Some((*owner, *field)),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(reads, [(a_owner, 0)]);
    for method in ["requestedB", "requestedC"] {
        let body = selected(method);
        let calls = (0..body.expression_count())
            .filter_map(|raw| {
                let FirExprKind::ConstructorCall(call) =
                    &body.expr(FirExprId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                call.external_capture_arguments.as_deref()
            })
            .collect::<Vec<_>>();
        let [arguments] = calls.as_slice() else {
            panic!("one separately streamed constructor call: {calls:?}")
        };
        let [argument] = *arguments else {
            panic!("one projected capture operand: {arguments:?}")
        };
        assert!(!argument.shared_cell_holder);
        assert!(
            matches!(body.expr(argument.value).expect("selected operand").kind,
            FirExprKind::ClassStorageRead { owner, field: 0 } if owner == a_owner)
        );
    }
}

#[test]
fn missing_ambiguous_and_malformed_constructor_sources_never_recover_a_shadowing_parameter() {
    let source =
        include_str!("../../../../tests/box_regressions/captureStorageConstructorFamilies.kt");
    for corruption in 0..3 {
        let missing_plan = corruption == 0;
        let malformed_plan = corruption == 2;
        let inputs =
            [crate::source::SourceInput::kotlin(source).with_file_stem("FirCaptureProjection")];
        let mut prepared = super::super::test_support::prepare_fir_source(
            &inputs,
            0,
            Box::new(crate::libraries::EmptySymbolSource),
            &crate::features::LangFeatures::new(),
        );
        if missing_plan {
            let info = &mut prepared.info;
            let before = info.expr_lowers.len();
            info.expr_lowers.retain(|_, lowering| {
                !matches!(
                    lowering,
                    crate::resolve::ExprLowering::ConstructorCaptures(_)
                )
            });
            assert!(
                info.expr_lowers.len() < before,
                "actual committed source plans removed"
            );
        }
        if malformed_plan {
            for lowering in prepared.info.expr_lowers.values_mut() {
                if let crate::resolve::ExprLowering::ConstructorCaptures(plan) = lowering {
                    if let crate::resolve::ConstructorCapturePlan::Selected(projected) =
                        plan.as_mut()
                    {
                        if let Some(first) = projected.first() {
                            let mut unused = first.clone();
                            unused.required = ClassCaptureIdentity::Value {
                                owner: crate::types::type_name("UnusedCapturePlanOwner"),
                                binding: u32::MAX,
                            };
                            let mut extended = projected.to_vec();
                            extended.push(unused);
                            *projected = extended.into_boxed_slice();
                        }
                    }
                }
            }
        }
        let source_id = prepared.source;
        let ordinary = prepared.ordinary.clone();
        let index = &prepared.index;
        let info = &prepared.info;
        let a_owner = (0..index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .find(|declaration| is_local_capture_subclass(index, *declaration))
            .expect("actual subclass declaration");
        let mut session = BodyCheckSession::default();
        let mut sink = StreamedBodySink::default();
        let mut rejected = Vec::new();
        let mut poisoned = false;
        for work in ordinary {
            let name = index.declaration_name(DeclarationId::from_raw(work.owner.raw()));
            let requested = matches!(name, Some("requestedB" | "requestedC"));
            let poisoned_owner = if malformed_plan && requested {
                let range = prepared
                    .active
                    .span(&prepared.file, work.declaration)
                    .expect("selected method source range");
                let selected = info
                    .resolved_constructors
                    .iter()
                    .filter(|(expression, _)| {
                        prepared
                            .file
                            .expr_span(**expression)
                            .is_some_and(|span| range.lo <= span.lo && span.hi <= range.hi)
                    })
                    .map(|(_, constructor)| {
                        index
                            .classifier_declaration(constructor.owner())
                            .expect("selected constructor classifier")
                    })
                    .collect::<Vec<_>>();
                let [target] = selected.as_slice() else {
                    panic!("one selected constructor in the requested method: {selected:?}")
                };
                *target
            } else {
                a_owner
            };
            let original = if requested && !missing_plan {
                let context = session
                    .class_bodies
                    .get_mut(&poisoned_owner)
                    .expect("completed real capture environment");
                let original = context.clone();
                assert!(!context.capture_values.is_empty());
                let conflicts = context
                    .capture_values
                    .iter()
                    .take(if malformed_plan {
                        1
                    } else {
                        context.capture_values.len()
                    })
                    .map(|(name, binding)| {
                        (
                            name.clone(),
                            ClassCaptureBinding {
                                field: u32::MAX,
                                ..*binding
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                context.capture_values.extend(conflicts);
                poisoned = true;
                Some(original)
            } else {
                None
            };
            let result = super::super::driver::check_and_dispatch_active_body_in_session(
                crate::fir::BodyCheckUnit {
                    file: &prepared.file,
                    info,
                    source: source_id,
                    index,
                },
                &prepared.active,
                work,
                prepared.sources.origins_mut(),
                &mut prepared.inline_bodies,
                &mut sink,
                &mut session,
            );
            if let Some(original) = original {
                session.class_bodies.insert(poisoned_owner, original);
            }
            if requested {
                assert!(
                    matches!(
                        result,
                        Err(CheckedBodyDriverFailure::Check(BodyCheckFailure {
                            kind: BodyCheckFailureKind::MissingStableCallTarget,
                            ..
                        }))
                    ),
                    "{name:?}: {result:?}"
                );
                rejected.push(name.expect("named selected body"));
            } else {
                result.expect("all unrelated complete bodies retain their real sources");
            }
        }
        assert_eq!(rejected, ["requestedB", "requestedC"]);
        assert_eq!(poisoned, !missing_plan);
    }
}

#[test]
fn a_local_constructor_in_a_lambda_captures_the_method_parameter_beside_outer_storage() {
    let source =
        include_str!("../../../../tests/box_regressions/captureStorageLocalShadowConstructor.kt");
    let (index, bodies) = checked_streamed_bodies(source);
    let selected = |name| {
        let mut selected = bodies.iter().filter(|body| {
            index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some(name)
        });
        let body = selected.next().expect("one selected body");
        assert!(selected.next().is_none());
        body
    };
    let outer = selected("captureLocal");
    let declarations = (0..outer.statement_count())
        .filter_map(|raw| {
            let FirStatementKind::LocalDeclaration {
                declaration,
                captures,
                ..
            } = &outer.statement(FirStatementId::from_raw(raw as u32))?.kind
            else {
                return None;
            };
            Some((*declaration, captures))
        })
        .collect::<Vec<_>>();
    let [(a, captures)] = declarations.as_slice() else {
        panic!("one outer-capturing class")
    };
    let [capture] = captures.as_ref() else {
        panic!("one outer value field")
    };
    assert!(capture.stored);
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::Value(outer.parameters()[0].value)
    );
    let own = selected("own");
    let reads = (0..own.expression_count())
        .filter_map(
            |raw| match &own.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::ClassStorageRead { owner, field } => Some((*owner, *field)),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(reads, [(*a, 0)]);
    let local = selected("local");
    assert_ne!(local.owner(), outer.owner());
    let parameter = local.parameters()[0].value;
    let declarations = (0..local.statement_count())
        .filter_map(|raw| {
            let FirStatementKind::LocalDeclaration {
                declaration,
                captures,
                ..
            } = &local.statement(FirStatementId::from_raw(raw as u32))?.kind
            else {
                return None;
            };
            Some((*declaration, captures))
        })
        .collect::<Vec<_>>();
    let [(b, captures)] = declarations.as_slice() else {
        panic!("one method-local class")
    };
    assert_ne!(a, b);
    let [capture] = captures.as_ref() else {
        panic!("one method-parameter capture")
    };
    assert!(capture.stored);
    assert!(!capture.shared_cell);
    assert_eq!(capture.source, FirLocalClassCaptureSource::Value(parameter));
    let lambdas = (0..local.expression_count())
        .filter_map(
            |raw| match &local.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::Lambda { body, .. } => Some(body),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    let [lambda] = lambdas.as_slice() else {
        panic!("one constructor-producing lambda")
    };
    let [capture] = lambda.captures() else {
        panic!("one selected outer parameter")
    };
    assert_eq!(capture.enclosing_depth, 0);
    assert_eq!(capture.source, FirCaptureSource::Value(parameter));
    assert_eq!(capture.ty.get(), Ty::String);
    assert!(!capture.shared_cell);
    let calls = (0..lambda.expression_count())
        .filter_map(|raw| {
            let FirExprKind::ConstructorCall(call) =
                &lambda.expr(FirExprId::from_raw(raw as u32))?.kind
            else {
                return None;
            };
            call.external_capture_arguments.as_deref()
        })
        .collect::<Vec<_>>();
    let [arguments] = calls.as_slice() else {
        panic!("one local-class construction")
    };
    let [argument] = *arguments else {
        panic!("one explicit lexical operand")
    };
    assert!(!argument.shared_cell_holder);
    assert_eq!(
        lambda.expr(argument.value).expect("committed source").kind,
        FirExprKind::CapturedValueRead {
            enclosing_depth: 0,
            source: parameter
        }
    );
}

// Common FIR source/lifetime contracts. The whole official range/map input already has runtime
// coverage under extensionFunctions/kt23675.kt in the shared versioned corpus inventory.
fn checked_receiver_constructor_bodies(source: &str) -> (ResolvedModuleIndex, Vec<FirBody>) {
    let inputs =
        [crate::source::SourceInput::kotlin(source).with_file_stem("ReceiverConstruction")];
    let mut prepared = super::super::test_support::prepare_fir_source(
        &inputs,
        0,
        super::super::test_support::jvm_stdlib_semantics(),
        &crate::features::LangFeatures::new(),
    );
    let mut sink = StreamedBodySink::default();
    prepared
        .check_all_bodies(&mut sink)
        .expect("complete receiver constructor FIR");
    (
        prepared.index,
        sink.0.into_iter().map(|(_, body)| body).collect(),
    )
}

fn receiver_constructor_body_tree(bodies: &[FirBody]) -> Vec<&FirBody> {
    let mut pending = bodies.iter().collect::<Vec<_>>();
    let mut complete = Vec::new();
    while let Some(body) = pending.pop() {
        complete.push(body);
        for raw in 0..body.expression_count() {
            if let Some(FirExpr {
                kind: FirExprKind::Lambda { body, .. },
                ..
            }) = body.expr(FirExprId::from_raw(raw as u32))
            {
                pending.push(body);
            }
        }
    }
    complete
}

fn receiver_capture_identity(
    bodies: &[&FirBody],
    declaration: DeclarationId,
) -> ClassCaptureIdentity {
    let captures = bodies
        .iter()
        .flat_map(|body| {
            (0..body.statement_count()).filter_map(move |raw| {
                match &body.statement(FirStatementId::from_raw(raw as u32))?.kind {
                    FirStatementKind::LocalDeclaration {
                        declaration: selected,
                        captures,
                        ..
                    } if *selected == declaration => Some(captures),
                    _ => None,
                }
            })
        })
        .collect::<Vec<_>>();
    let [captures] = captures.as_slice() else {
        panic!("one classifier capture declaration")
    };
    let [capture] = captures.as_ref() else {
        panic!("one receiver capture")
    };
    let identity = capture
        .capture_identity
        .expect("selected receiver capture identity");
    assert!(matches!(identity, ClassCaptureIdentity::Receiver(_)));
    identity
}

#[test]
fn a_constructor_inside_an_initializer_lambda_reads_its_class_captured_receiver() {
    let source = include_str!("fixtures/receiverConstructorProjection.kt");
    let (index, root_bodies) = checked_receiver_constructor_bodies(source);
    let bodies = receiver_constructor_body_tree(&root_bodies);
    let calls = bodies
        .iter()
        .flat_map(|body| {
            (0..body.expression_count()).filter_map(move |raw| {
                let FirExprKind::ConstructorCall(call) =
                    &body.expr(FirExprId::from_raw(raw as u32))?.kind
                else {
                    return None;
                };
                call.external_capture_arguments
                    .as_ref()
                    .map(|arguments| (body, call, arguments))
            })
        })
        .collect::<Vec<_>>();
    let [(body, call, arguments)] = calls.as_slice() else {
        panic!("one separately checked receiver constructor")
    };
    assert!(body.local_callable().is_some());
    let [argument] = arguments.as_ref() else {
        panic!("one receiver operand: {arguments:?}")
    };
    assert!(!argument.shared_cell_holder);
    let owner = body
        .lexical_class_owner()
        .expect("initializer's captured classifier");
    let FirConstructorTarget::Module { declaration, .. } = call.target else {
        panic!("selected source constructor")
    };
    let child = index
        .callable(declaration)
        .and_then(|callable| index.declaration_anchor(callable.declaration))
        .and_then(|anchor| anchor.owner)
        .expect("constructed classifier");
    assert_ne!(owner, child);
    // The lambda runs in the owner's initializer, so like kotlinc it takes the receiver from the
    // constructor parameter: a capture the constructor hands it, never a field of the owner.
    let FirExprKind::ConstructorCaptureRead {
        owner: selected,
        field,
        shared_cell,
        site,
    } = body.expr(argument.value).expect("receiver operand").kind
    else {
        panic!("captured constructor-parameter operand")
    };
    assert_eq!((selected, field, shared_cell), (owner, 0, false));
    assert_eq!(
        site,
        crate::fir::FirConstructorCaptureSite::Captured { enclosing_depth: 0 }
    );
    let [capture] = body.captures() else {
        panic!("one lambda capture: {:?}", body.captures())
    };
    assert_eq!(
        capture.source,
        crate::fir::FirCaptureSource::ConstructorPrefix { owner, field: 0 }
    );
    assert_eq!((capture.enclosing_depth, capture.shared_cell), (0, false));
    assert_eq!(
        receiver_capture_identity(&bodies, owner),
        receiver_capture_identity(&bodies, child)
    );
}

#[test]
fn an_inner_same_typed_receiver_keeps_its_own_constructor_source() {
    let source = include_str!("fixtures/distinctReceiverConstructors.kt");
    let (index, root_bodies) = checked_receiver_constructor_bodies(source);
    let bodies = receiver_constructor_body_tree(&root_bodies);
    let mut class_sources = Vec::new();
    let mut receiver_sources = Vec::new();
    for body in &bodies {
        for raw in 0..body.expression_count() {
            let Some(expression) = body.expr(FirExprId::from_raw(raw as u32)) else {
                continue;
            };
            let FirExprKind::ConstructorCall(call) = &expression.kind else {
                continue;
            };
            let Some(arguments) = call.external_capture_arguments.as_ref() else {
                continue;
            };
            let [argument] = arguments.as_ref() else {
                panic!("one receiver operand")
            };
            assert!(!argument.shared_cell_holder);
            let FirConstructorTarget::Module { declaration, .. } = call.target else {
                panic!("selected source constructor")
            };
            let target = index
                .callable(declaration)
                .and_then(|callable| index.declaration_anchor(callable.declaration))
                .and_then(|anchor| anchor.owner)
                .expect("constructed classifier");
            let selected = body
                .expr(argument.value)
                .expect("selected receiver operand");
            assert_eq!(selected.ty.get(), Ty::obj("Context"));
            match selected.kind {
                // The lambda holding the construction captured the host's stored receiver.
                FirExprKind::ClassStorageCaptureRead {
                    owner,
                    field: 0,
                    shared_cell: false,
                    ..
                } => class_sources.push((owner, target)),
                FirExprKind::CapturedImplicitReceiver {
                    enclosing_depth: 0,
                    current: true,
                    depth: 0,
                    ref path,
                } if path.is_empty() => receiver_sources.push(target),
                ref other => panic!("exact distinct receiver source: {other:?}"),
            }
        }
    }
    let [(host, old)] = class_sources.as_slice() else {
        panic!("one original receiver stored by its host")
    };
    let [fresh] = receiver_sources.as_slice() else {
        panic!("one newly supplied receiver")
    };
    let original = receiver_capture_identity(&bodies, *host);
    assert_eq!(receiver_capture_identity(&bodies, *old), original);
    assert_ne!(receiver_capture_identity(&bodies, *fresh), original);
}

#[test]
fn a_local_superclass_closure_keeps_its_selected_outer_class_role() {
    // The complete official corpus case retains its runtime coverage under
    // closures/captureInSuperConstructorCall/kt4174.kt.
    let source = include_str!("fixtures/localSuperclassOuterCapture.kt");
    let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("LocalOuterCapture")];
    let mut prepared = super::super::test_support::prepare_fir_source(
        &inputs,
        0,
        Box::new(crate::libraries::EmptySymbolSource),
        &crate::features::LangFeatures::new(),
    );
    let mut sink = StreamedBodySink::default();
    prepared
        .check_all_bodies(&mut sink)
        .expect("complete outer capture FIR");
    let index = &prepared.index;
    let roots = sink.0.into_iter().map(|(_, body)| body).collect::<Vec<_>>();
    let bodies = receiver_constructor_body_tree(&roots);
    let declarations = bodies
        .iter()
        .flat_map(|body| {
            (0..body.statement_count()).filter_map(move |raw| {
                match &body.statement(FirStatementId::from_raw(raw as u32))?.kind {
                    FirStatementKind::LocalDeclaration {
                        declaration,
                        captures,
                        ..
                    } => Some((declaration, captures)),
                    _ => None,
                }
            })
        })
        .collect::<Vec<_>>();
    let [(local, captures)] = declarations.as_slice() else {
        panic!("one complete local superclass declaration")
    };
    assert_eq!(
        index.recorded_direct_supertypes(
            index
                .classifier_identity(**local)
                .expect("local classifier")
        ),
        Some(vec![crate::types::type_name("C")])
    );
    let [capture] = captures.as_ref() else {
        panic!("one enclosing-class capture: {captures:?}")
    };
    let outer = crate::types::type_name("B");
    let (transient, _) = prepared
        .active
        .class(&prepared.file, **local)
        .expect("selected local classifier source");
    let [selected] = prepared
        .info
        .local_class_captures_by_class
        .get(&transient)
        .expect("completed local capture inventory")
        .as_slice()
    else {
        panic!("one declaration-owned outer capture")
    };
    assert_eq!(selected.receiver_capture, None);
    assert_eq!(
        selected.source_identity(outer),
        Some(ClassCaptureIdentity::EnclosingClass(outer))
    );
    assert!(matches!(
        selected.source,
        crate::resolve::AnonymousObjectCaptureSource::EnclosingInstance {
            current: true,
            depth: 0
        }
    ));
    assert_eq!(
        capture.capture_identity,
        Some(ClassCaptureIdentity::EnclosingClass(outer))
    );
    assert_eq!(capture.ty.get(), Ty::obj_name(outer));
    assert_eq!(capture.source, FirLocalClassCaptureSource::DispatchReceiver);
    assert!(!capture.shared_cell);
    assert_eq!(
        capture.receiver,
        Some(crate::fir::FirCapturedReceiver::Enclosing {
            classifier: outer,
            owner: Some(crate::fir::EnclosingInstanceOwner {
                declaration: index
                    .classifier_declaration(outer)
                    .expect("selected outer declaration"),
                kind: crate::fir::EnclosingInstanceKind::Classifier,
            }),
        })
    );
}

#[test]
fn member_lambdas_capture_the_class_field_values_not_the_instance() {
    let source = r#"
        class Text { fun append(value: Int) {} }
        inline fun twice(step: () -> Unit) { step(); step() }
        fun make(): Any {
            val text = Text()
            var count = 0
            return object {
                fun update() { twice { text.append(count); count += 1 } }
            }
        }
    "#;
    let (index, bodies) = checked_streamed_bodies(source);
    let update = bodies
        .iter()
        .find(|body| {
            index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some("update")
        })
        .expect("the object's member body");
    let object = index
        .declaration_anchor(DeclarationId::from_raw(update.owner().raw()))
        .and_then(|anchor| anchor.owner)
        .expect("the member belongs to the anonymous object");
    let lambda = (0..update.expression_count())
        .find_map(
            |raw| match &update.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::Lambda { body, .. } => Some(body),
                _ => None,
            },
        )
        .expect("the member passes a lambda");
    let captures = lambda
        .captures()
        .iter()
        .map(|capture| (capture.enclosing_depth, capture.source, capture.shared_cell))
        .collect::<Vec<_>>();
    assert_eq!(
        captures,
        [
            (
                0,
                crate::fir::FirCaptureSource::ClassStorage {
                    owner: object,
                    field: 1,
                },
                false,
            ),
            (
                0,
                crate::fir::FirCaptureSource::ClassStorage {
                    owner: object,
                    field: 0,
                },
                true,
            ),
        ]
    );
    assert_eq!(lambda.implicit_receiver_captures(), []);
}

#[test]
fn nested_anonymous_object_in_delegated_property_drops_provisional_receiver_overlay() {
    let source = r#"
        // WITH_STDLIB
        interface Item { fun f(): Int }
        interface Holder { fun read(): Item; fun readAny(): Any }
        class Factory {
            fun make(): Holder = object : Holder {
                val item: Item by lazy { object : Item { override fun f(): Int = 1 } }
                val anyItem: Any by lazy { object : Item { override fun f(): Int = 2 } }
                override fun read(): Item = item
                override fun readAny(): Any = anyItem
            }
        }
    "#;
    let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("FirLocalCapture")];
    let mut prepared = super::super::test_support::prepare_fir_source(
        &inputs,
        0,
        super::super::test_support::jvm_stdlib_semantics(),
        &crate::features::LangFeatures::new(),
    );
    let mut sink = StreamedBodySink::default();
    prepared
        .check_all_bodies(&mut sink)
        .expect("delegated nested anonymous object must type-check and build clean FIR");
    let index = prepared.index;
    let bodies: Vec<FirBody> = sink.0.into_iter().map(|(_, body)| body).collect();
    let find_object = |property_name: &str| {
        let property = bodies
            .iter()
            .find(|body| {
                index.declaration_name(DeclarationId::from_raw(body.owner().raw()))
                    == Some(property_name)
            })
            .unwrap_or_else(|| panic!("checked delegate body for {property_name}"));
        let lambda = (0..property.expression_count())
            .find_map(
                |raw| match &property.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::Lambda { body, .. } => Some(body),
                    _ => None,
                },
            )
            .expect("lazy initializer lambda");
        let object = (0..lambda.expression_count())
            .find_map(
                |raw| match &lambda.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::AnonymousObject(object) => Some(object),
                    _ => None,
                },
            )
            .expect("nested anonymous object inside delegate initializer");
        (lambda.captures().to_vec(), object.captures.clone())
    };
    let (item_lambda_captures, item_object_captures) = find_object("item");
    assert!(
        item_lambda_captures.is_empty(),
        "lazy lambda should not capture unused enclosing receivers: {item_lambda_captures:?}"
    );
    assert!(
        item_object_captures.is_empty(),
        "nested anonymous object should not conserve provisional overlay captures: {item_object_captures:?}"
    );
    let (any_lambda_captures, any_object_captures) = find_object("anyItem");
    assert!(
        any_lambda_captures.is_empty(),
        "retried delegate lazy lambda should not capture unused receivers: {any_lambda_captures:?}"
    );
    assert!(
        any_object_captures.is_empty(),
        "retried delegate nested object should not conserve provisional overlay captures: {any_object_captures:?}"
    );
}

#[test]
fn local_superclass_forwarded_captures_stay_unstored_unless_read_by_members() {
    fn local_capture_lists(source: &str) -> Vec<Vec<(String, bool)>> {
        let (index, bodies) = checked_streamed_bodies(source);
        let box_body = bodies
            .iter()
            .find(|body| {
                index.declaration_name(DeclarationId::from_raw(body.owner().raw())) == Some("box")
            })
            .expect("box body");
        let FirExprKind::Block { statements, .. } = &box_body
            .expr(root_expression(box_body))
            .expect("box block")
            .kind
        else {
            panic!("expected block body");
        };
        statements
            .iter()
            .filter_map(|statement| box_body.statement(*statement))
            .filter_map(|statement| match &statement.kind {
                FirStatementKind::LocalDeclaration {
                    captures,
                    capture_order,
                    ..
                } => Some(
                    capture_order
                        .iter()
                        .map(|&index| {
                            let capture = &captures[index as usize];
                            (capture.name.to_string(), capture.stored)
                        })
                        .collect(),
                ),
                _ => None,
            })
            .collect()
    }

    let subclass_only = r#"
        fun box(): String {
            val forwarded = "O"
            val storedToo = "K"
            open class Base {
                open fun first(): String = forwarded
                open fun second(): String = storedToo
            }
            class Derived : Base() {
                fun readStoredToo(): String = storedToo
            }
            return Derived().first() + Derived().readStoredToo()
        }
    "#;
    let subclass_captures = local_capture_lists(subclass_only);
    assert_eq!(
        subclass_captures.as_slice(),
        [
            vec![
                ("forwarded".to_string(), true),
                ("storedToo".to_string(), true),
            ],
            vec![
                ("forwarded".to_string(), false),
                ("storedToo".to_string(), true),
            ],
        ]
    );

    let anon_source = r#"
        fun box(): String {
            val forwarded = "OK"
            open class Base {
                open fun result(): String = forwarded
            }
            val obj = object : Base() {}
            return obj.result()
        }
    "#;
    let (_, anon_bodies) = checked_streamed_bodies(anon_source);
    let anon_box = anon_bodies
        .iter()
        .find_map(|body| {
            (0..body.expression_count()).find_map(|raw| {
                match &body.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::AnonymousObject(object) => Some(
                        object
                            .captures
                            .iter()
                            .map(|capture| (capture.name.to_string(), capture.stored))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                }
            })
        })
        .expect("anonymous object");
    assert_eq!(anon_box, vec![("forwarded".to_string(), false)]);

    let constructed_in_member = r#"
        fun box(): String {
            val value = "OK"
            open class Base {
                open fun result(): String = value
            }
            class Derived : Base() {
                fun make(): Base = Base()
            }
            return Derived().make().result()
        }
    "#;
    let constructed_captures = local_capture_lists(constructed_in_member);
    assert_eq!(
        constructed_captures.as_slice(),
        [
            vec![("value".to_string(), true)],
            vec![("value".to_string(), true)],
        ]
    );

    let three_level = r#"
        fun box(): String {
            val value = "OK"
            open class Base {
                open fun result(): String = value
            }
            open class Mid : Base()
            class Sub : Mid()
            return Sub().result()
        }
    "#;
    let three_level_captures = local_capture_lists(three_level);
    assert_eq!(
        three_level_captures.as_slice(),
        [
            vec![("value".to_string(), true)],
            vec![("value".to_string(), false)],
            vec![("value".to_string(), false)],
        ]
    );
}
