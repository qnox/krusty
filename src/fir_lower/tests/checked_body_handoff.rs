//! Checked bodies as common lowering receives them: the front end selects, the lowering emits
//! exactly that selection.

use crate::fir::body_check_test_support::{
    checked_function_body_with_platform, expressions, jvm_semantics, jvm_stdlib_semantics,
    local_delegate_access_plans, production_analysis, root_expression, singleton_extension_source,
    DELEGATE,
};
use crate::fir::{
    BodyOwnerId, ControlTargetId, DeclarationId, DeclarationKind, FirBody, FirCallTarget,
    FirCallableReferenceBinding, FirCallableReferenceTarget, FirExpr, FirExprId, FirExprKind,
    FirJumpKind, FirLocalClassCaptureSource, FirStatement, FirStatementId, FirStatementKind,
    FirValueParameter, OriginId, ResolvedModuleIndex, ResolvedTy, SourceFileId,
};
use crate::types::Ty;

#[test]
fn nested_inline_break_keeps_its_enclosing_loop_coordinate_through_lowering() {
    let (body, index) = checked_function_body_with_platform(
        "fun run() { while (true) { \"\".let { it.run { break } } } }\n",
        "run",
        jvm_semantics(),
    );
    let outer_target = (0..body.statement_count())
        .find_map(|raw| {
            let statement = body.statement(FirStatementId::from_raw(raw as u32))?;
            let FirStatementKind::Loop { target, .. } = statement.kind else {
                return None;
            };
            Some(target)
        })
        .expect("outer while target");

    fn inline_break(body: &FirBody) -> Option<(u32, ControlTargetId)> {
        for raw in 0..body.expression_count() {
            let expression = body.expr(FirExprId::from_raw(raw as u32))?;
            match &expression.kind {
                FirExprKind::Jump {
                    kind: FirJumpKind::Break { target_depth },
                    target,
                    value: None,
                } => return Some((*target_depth, *target)),
                FirExprKind::Lambda { body, .. } => {
                    if let Some(jump) = inline_break(body) {
                        return Some(jump);
                    }
                }
                _ => {}
            }
        }
        None
    }
    assert_eq!(inline_break(&body), Some((2, outer_target)));

    let mut ir = crate::ir::IrFile::default();
    crate::fir_lower::lower_body(body, &index, &mut ir)
        .expect("checked inline break must lower without lookup");
    let outer_label = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            crate::ir::IrExpr::While {
                label: Some(label), ..
            } if label.starts_with("$fir_control_") => Some(label.clone()),
            _ => None,
        })
        .expect("lowered outer while label");
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        crate::ir::IrExpr::Break {
            label: Some(label), ..
        } if label == &outer_label
    )));
}

#[test]
fn local_function_and_parameter_annotations_align_with_lifted_parameters() {
    let (body, index) = checked_function_body_with_platform(
        "@kotlin.annotation.Retention(kotlin.annotation.AnnotationRetention.RUNTIME)\n\
         annotation class RT(val value: String)\n\
         @kotlin.annotation.Retention(kotlin.annotation.AnnotationRetention.BINARY)\n\
         annotation class BIN(val value: String)\n\
         fun outer(cap: Int): String {\n\
             @RT(\"local\")\n\
             fun String.local(@BIN(\"param\") x: Int): String = \"$this:$cap:$x\"\n\
             return \"a\".local(1)\n\
         }\n",
        "outer",
        jvm_stdlib_semantics(),
    );
    let local_body = (0..body.statement_count())
        .find_map(|raw| {
            let statement = body
                .statement(FirStatementId::from_raw(raw as u32))
                .expect("FIR statement");
            match &statement.kind {
                FirStatementKind::LocalFunction { body, .. } => Some(body.as_ref()),
                _ => None,
            }
        })
        .expect("checked local function body");
    let checked = local_body
        .local_annotations()
        .expect("checked local function must retain its annotations");
    assert!(checked
        .function
        .applications()
        .any(|annotation| annotation.internal.matches("RT")));
    assert_eq!(checked.parameters.len(), 1);
    assert!(checked.parameters[0]
        .applications()
        .any(|annotation| annotation.internal.matches("BIN")));

    let mut ir = crate::ir::IrFile::default();
    crate::fir_lower::lower_body(body, &index, &mut ir).expect("lower outer body");
    let local_fid = ir
        .functions
        .iter()
        .enumerate()
        .find_map(|(ordinal, function)| {
            (ir.facts(ordinal as u32).source_name.as_deref() == Some("local")
                && !function.params.is_empty())
            .then_some(ordinal as u32)
        })
        .expect("lowered local function");
    assert!(ir
        .function_annotations
        .get(&local_fid)
        .is_some_and(|annotations| {
            annotations
                .applications()
                .any(|annotation| annotation.internal.matches("RT"))
        }));
    let param_annotations = &ir.declared_parameters(local_fid).annotations;
    assert_eq!(
        param_annotations.len(),
        3,
        "physical order is extension receiver, captured value, value parameter"
    );
    assert!(param_annotations[0].retains_none());
    assert!(param_annotations[1].retains_none());
    assert!(param_annotations[2]
        .applications()
        .any(|annotation| annotation.internal.matches("BIN")));
}

#[test]
fn bound_external_extension_reference_on_a_singleton_publishes_the_exact_edge_classifier() {
    let singleton = crate::types::type_name("Token");
    let (body, index) = checked_function_body_with_platform(
        "object Token\nfun reference(): () -> Int = Token::read\n",
        "reference",
        singleton_extension_source(),
    );
    let FirExprKind::CallableReference {
        target: FirCallableReferenceTarget::External {
            singleton_dispatch, ..
        },
        binding,
        extension_receiver: Some(receiver),
        ..
    } = &body
        .expr(root_expression(&body))
        .expect("bound singleton extension reference")
        .kind
    else {
        panic!("the provider extension must remain a bound external reference")
    };
    assert_eq!(*binding, FirCallableReferenceBinding::Bound);
    assert_eq!(*singleton_dispatch, Some(singleton));
    assert!(matches!(
        body.expr(receiver.value).map(|expression| &expression.kind),
        Some(FirExprKind::SingletonValue { classifier }) if *classifier == singleton
    ));

    let mut ir = crate::ir::IrFile::default();
    let lowered =
        crate::fir_lower::lower_body(body, &index, &mut ir).expect("checked reference lowers");
    assert_eq!(
        ir.external_singleton_dispatches
            .values()
            .copied()
            .collect::<Vec<_>>(),
        [singleton]
    );
    let generated_calls = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expression)| {
            matches!(
                expression,
                crate::ir::IrExpr::Call { callee, .. }
                    if matches!(**callee, crate::ir::Callee::External { .. })
            )
            .then_some(id as crate::ir::ExprId)
        })
        .collect::<Vec<_>>();
    assert_eq!(generated_calls.len(), 1, "{generated_calls:?}");
    let call = generated_calls[0];
    assert_eq!(ir.checked_type(call), Some(crate::types::Ty::Int));
    let (_, _, inline_template, _) = ir
        .callable_reference_inline_template(lowered.roots[0])
        .expect("external callable reference has an inline invocation template");
    let (_, copies) = crate::ir::clone_expression_dag(&mut ir, inline_template);
    assert_eq!(
        ir.checked_type(copies[&call]),
        Some(crate::types::Ty::Int),
        "the inlined adapter call retains the selected result type"
    );
}

#[test]
fn bound_external_extension_reference_on_a_local_does_not_publish_singleton_authority() {
    let (body, index) = checked_function_body_with_platform(
        "class Token\nfun reference(token: Token): () -> Int = token::read\n",
        "reference",
        singleton_extension_source(),
    );
    let FirExprKind::CallableReference {
        target: FirCallableReferenceTarget::External {
            singleton_dispatch, ..
        },
        binding,
        extension_receiver: Some(receiver),
        ..
    } = &body
        .expr(root_expression(&body))
        .expect("bound local extension reference")
        .kind
    else {
        panic!("the provider extension must remain a bound external reference")
    };
    assert_eq!(*binding, FirCallableReferenceBinding::Bound);
    assert_eq!(*singleton_dispatch, None);
    assert!(matches!(
        body.expr(receiver.value).map(|expression| &expression.kind),
        Some(FirExprKind::ValueRead(_))
    ));

    let mut ir = crate::ir::IrFile::default();
    crate::fir_lower::lower_body(body, &index, &mut ir).expect("checked reference lowers");
    assert!(ir.external_singleton_dispatches.is_empty());
}

#[test]
fn class_capture_write_lowers_its_declared_cell_type() {
    let mut index = ResolvedModuleIndex::default();
    let classifier = crate::types::type_name("test/CaptureOwner");
    let declaration = index.intern_checked_local_declaration(
        crate::fir::DeclarationAnchor {
            source: SourceFileId::from_raw(0),
            range: crate::diag::Span::new(0, 1),
            owner: None,
            kind: DeclarationKind::Classifier,
            sibling: 0,
        },
        crate::fir::ResolvedDeclarationHeader {
            kind: DeclarationKind::Classifier,
            owner: None,
            name: None,
            visibility: crate::types::Visibility::Private,
            flags: crate::fir::DeclarationFlags::default()
                .with(crate::fir::DeclarationFlags::LOCAL_CLASS, true),
            initialization_order: None,
        },
        "CaptureOwner",
    );
    index
        .publish_classifier_header(declaration, classifier, None, [], [], [], [])
        .unwrap();

    let result = Ty::obj_args("kotlin/Result", &[Ty::String]);
    let nullable_result = Ty::nullable(result);
    let mut ir = crate::ir::IrFile::default();
    let mut owner = crate::ir::IrClass::synthetic(classifier);
    owner.fields.push(crate::ir::IrField::new(
        "outcome".to_string(),
        nullable_result,
    ));
    let owner = ir.add_class(owner);
    ir.checked_classifier_classes.insert(declaration, owner);
    ir.shared_class_capture_fields
        .insert((owner, 0), nullable_result);

    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(declaration.raw()));
    let parameter = body.allocate_local_value();
    body.add_parameter(FirValueParameter::bound(
        origin,
        parameter,
        ResolvedTy::new(result).unwrap(),
    ));
    let read = body.add_expr(FirExpr {
        origin,
        ty: ResolvedTy::new(result).unwrap(),
        kind: FirExprKind::ValueRead(parameter),
    });
    let write = body.add_expr(FirExpr {
        origin,
        ty: ResolvedTy::new(Ty::Unit).unwrap(),
        kind: FirExprKind::ClassStorageSharedWrite {
            owner: declaration,
            enclosing_depth: 0,
            field: 0,
            element: ResolvedTy::new(nullable_result).unwrap(),
            value: read,
            conversion: None,
        },
    });
    let statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(write),
    });
    body.push_root(statement);

    let lowered = crate::fir_lower::lower_body(body, &index, &mut ir).unwrap();
    let [root] = lowered.roots.as_ref() else {
        panic!("one shared-cell write root expected")
    };
    let crate::ir::IrExpr::RefSet { elem, value, .. } = ir.expr(*root) else {
        panic!("checked class-capture write must lower to a shared-cell write")
    };
    assert_eq!(*elem, nullable_result);
    assert!(matches!(ir.expr(*value), crate::ir::IrExpr::GetValue(1)));
}

#[test]
fn external_extension_on_a_singleton_publishes_the_exact_call_edge_classifier() {
    let singleton = crate::types::type_name("Token");
    let (body, index) = checked_function_body_with_platform(
        "object Token\nfun box(): Int = Token.read()\n",
        "box",
        singleton_extension_source(),
    );
    let call = body
        .expr(root_expression(&body))
        .expect("singleton extension call");
    let FirExprKind::Call(call) = &call.kind else {
        panic!("the selected external extension must remain a checked call")
    };
    let FirCallTarget::External {
        singleton_dispatch, ..
    } = &call.target
    else {
        panic!("the provider extension must keep its external identity")
    };
    assert_eq!(*singleton_dispatch, Some(singleton));
    let receiver = call
        .extension_receiver
        .expect("the object value is the extension receiver");
    assert!(matches!(
        body.expr(receiver.value).map(|expression| &expression.kind),
        Some(FirExprKind::SingletonValue { classifier }) if *classifier == singleton
    ));

    let mut ir = crate::ir::IrFile::default();
    crate::fir_lower::lower_body(body, &index, &mut ir).expect("checked body lowers");
    let singleton_edges = ir
        .external_singleton_dispatches
        .iter()
        .map(|(&expression, &selected)| (expression, selected))
        .collect::<Vec<_>>();
    let [(expression, selected)] = singleton_edges.as_slice() else {
        panic!("one exact singleton call edge must be published")
    };
    assert_eq!(*selected, singleton);
    assert!(matches!(
        ir.expr(*expression),
        crate::ir::IrExpr::Call {
            callee,
            dispatch_receiver: Some(_),
            ..
        } if matches!(
            &**callee,
            crate::ir::Callee::External { target, .. }
                if *target == crate::fir::ExternalCallableId::from_raw(702)
        )
    ));
}

fn checked_production_function_body(source: &str, function_name: &str) -> FirBody {
    struct FunctionBody<'a> {
        name: &'a str,
        selected: Option<FirBody>,
    }

    impl crate::compiler::CheckedBodyObserver for FunctionBody<'_> {
        fn begin_module(&mut self, _module: crate::compiler::ObservedModule<'_>) {}

        fn observe(&mut self, observed: crate::compiler::ObservedBody<'_>) {
            let declaration = DeclarationId::from_raw(observed.owner.raw());
            if observed
                .declarations
                .function(observed.file, declaration)
                .is_some_and(|function| function.name == self.name)
            {
                assert!(
                    self.selected.is_none(),
                    "one selected function body expected"
                );
                self.selected = Some(observed.body.clone());
            }
        }
    }

    let mut diagnostics = crate::diag::DiagSink::new();
    let analysis = production_analysis(source, &mut diagnostics);
    let mut observer = FunctionBody {
        name: function_name,
        selected: None,
    };
    crate::compiler::lower_analyzed_observing(
        analysis,
        &["DelegateFir".to_string()],
        &mut observer,
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    observer
        .selected
        .expect("the production pass checks the selected body")
}

#[test]
fn an_anonymous_member_with_its_own_delegate_does_not_capture_an_unused_outer_delegate() {
    let body = checked_production_function_body(
        &format!(
            "{DELEGATE}fun make(): String {{
                val outer by Delegate(\"O\")
                val holder = object {{
                    fun read(): String {{ val inner by Delegate(\"K\"); return inner }}
                }}
                return outer + holder.read()
            }}"
        ),
        "make",
    );
    let [outer] = body.local_delegate_plans() else {
        panic!("the enclosing body retains its own delegate plan")
    };
    assert_eq!(outer.storage_type.get(), Ty::obj("Delegate"));
    assert_eq!(outer.property_type.get(), Ty::String);
    assert_eq!(local_delegate_access_plans(&body), [outer.declaration]);
    let objects = expressions(&body)
        .filter_map(|expression| match &expression.kind {
            FirExprKind::AnonymousObject(object) => Some(object),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [object] = objects.as_slice() else {
        panic!("one anonymous member owner expected")
    };
    assert!(object.captures.is_empty(), "{:?}", object.captures);
}

#[test]
fn an_anonymous_member_read_captures_the_selected_delegate_storage_identity() {
    let body = checked_production_function_body(
        &format!(
            "{DELEGATE}fun make(): Any {{
                val outer by Delegate(\"OK\")
                return object {{ fun read(): String = outer }}
            }}"
        ),
        "make",
    );
    let [outer] = body.local_delegate_plans() else {
        panic!("the selected outer property retains its semantic delegate plan")
    };
    assert_eq!(outer.storage_type.get(), Ty::obj("Delegate"));
    assert_eq!(outer.property_type.get(), Ty::String);
    let objects = expressions(&body)
        .filter_map(|expression| match &expression.kind {
            FirExprKind::AnonymousObject(object) => Some(object),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [object] = objects.as_slice() else {
        panic!("one anonymous member owner expected")
    };
    let [capture] = object.captures.as_ref() else {
        panic!(
            "one selected delegate storage capture expected: {:?}",
            object.captures
        )
    };
    assert!(capture.stored);
    assert!(!capture.shared_cell);
    assert_eq!(capture.ty, outer.storage_type);
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must remain a checked block")
    };
    let FirStatementKind::Local { target, .. } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("the first local owns the delegate storage")
    };
    assert_eq!(capture.source, FirLocalClassCaptureSource::Value(*target));
}

#[test]
fn member_extension_delegate_preserves_enum_entry_instance_owner() {
    let body = checked_production_function_body(
        "class Delegate
         enum class Scope {
             ENTRY {
                 override fun read(): String { val value by Delegate(); return value }
             };
             operator fun Delegate.getValue(owner: Any?, property: Any?): String = \"OK\"
             abstract fun read(): String
         }
",
        "read",
    );
    let [plan] = body.local_delegate_plans() else {
        panic!("the entry's local delegated property retains one plan")
    };
    assert!(matches!(
        &plan.get_value_dispatch,
        Some(crate::fir::FirLocalDelegateDispatchParameter::ImplicitReceiver(
            crate::fir::FirCapturedReceiver::Enclosing {
                classifier,
                owner: Some(crate::fir::EnclosingInstanceOwner {
                    kind: crate::fir::EnclosingInstanceKind::Classifier,
                    ..
                }),
            }
        )) if *classifier == crate::types::type_name("Scope$ENTRY")
    ));
}

#[test]
fn lambda_expression_annotations_are_the_annotations_of_its_lifted_function() {
    let (body, index) = checked_function_body_with_platform(
        "@kotlin.annotation.Target(kotlin.annotation.AnnotationTarget.EXPRESSION)\n\
         @kotlin.annotation.Retention(kotlin.annotation.AnnotationRetention.SOURCE)\n\
         annotation class RT(val value: String)\n\
         fun hold(block: () -> Unit) {}\n\
         fun outer() {\n\
             hold(@RT(\"first\") { })\n\
             val stored = @RT(\"second\") { }\n\
             hold { }\n\
         }\n",
        "outer",
        jvm_stdlib_semantics(),
    );
    let mut ir = crate::ir::IrFile::default();
    crate::fir_lower::lower_body(body, &index, &mut ir).expect("lower outer body");
    let rt = crate::types::type_name("RT");
    let annotated = (0..ir.functions.len() as u32)
        .filter(|function| {
            ir.function_source_annotations
                .get(function)
                .is_some_and(|sources| sources.contains(&rt))
        })
        .count();
    assert_eq!(annotated, 2, "the two annotated lambdas, not the plain one");
}
