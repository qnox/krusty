use crate::features::Session;
use crate::fir::{
    BodyOwnerId, CallableId, DeclarationId, ExternalCallableId, FirAnnotationConstruction, FirBody,
    FirCall, FirCallArgument, FirCallTarget, FirCallableReferenceBinding,
    FirCallableReferenceTarget, FirCapture, FirCatch, FirConstant, FirConstructorCall,
    FirConstructorTarget, FirConversion, FirConversionKind, FirExpr, FirExprKind, FirIntrinsic,
    FirJumpKind, FirLocalCallableRef, FirPropertyReferenceTarget, FirPropertyTarget, FirReceiver,
    FirStatement, FirStatementKind, FirVarargElement, OriginId, ResolvedModuleIndex, ResolvedTy,
};
use crate::ir::{
    Callee, IrBinOp, IrCheckedArgument, IrCheckedOperation, IrConst, IrExpr, IrFile, IrIntrinsic,
    IrTypeOp,
};
use crate::types::{Ty, TyKind};

mod argument_boundaries;
mod arithmetic_result_types;
mod callable_body_returns;
mod catch_clauses;
mod checked_hierarchy;
mod checked_operand_types;
mod checked_substitutions;
mod concatenation_forms;
mod enum_realization;
mod external_constructions;
mod external_references;
mod inline_only;
mod inline_plan_tests;
mod integral_constants;
mod lambda_return_flow;
mod local_call_parameters;
mod local_classifier_provenance;
mod lowering_temporaries;
mod property_reference_realization;
mod ranges;

pub(crate) use super::single_source_lowering::{
    lower_single_source, lower_single_source_with_jvm_stdlib, lower_single_source_with_platform,
    lower_source_from_set, lower_source_from_set_with_inlining, lower_with_jvm_stdlib_into,
};
use lambda_return_flow::expression_subtree_contains;

use super::lower_body;

#[path = "callable_references/tests.rs"]
mod callable_reference_tests;

#[test]
fn char_arithmetic_result_type_survives_nested_common_lowering() {
    let ir = lower_single_source(
        "fun compare(value: Char): Boolean = (value - 1) <= value\n",
        "CharNestedArithmetic",
    );
    let subtraction = ir
        .exprs
        .iter()
        .enumerate()
        .find_map(|(expression, node)| {
            matches!(
                node,
                IrExpr::PrimitiveBinOp {
                    op: IrBinOp::Sub,
                    ..
                }
            )
            .then_some(expression as u32)
        })
        .expect("lowered Char subtraction");
    assert_eq!(ir.logical_type(subtraction), Some(Ty::Char));
}

#[test]
fn lateinit_local_materializes_null_storage_before_checked_reads() {
    let ir = lower_single_source(
        "fun read(): String { lateinit var value: String; return value }\n",
        "LateinitLocalStorage",
    );
    let declaration = ir
        .value_names
        .iter()
        .find_map(|(&expression, name)| (name == "value").then_some(expression))
        .expect("lateinit local declaration");
    assert!(matches!(
        ir.expr(declaration),
        IrExpr::Variable {
            ty: Ty::String,
            init: Some(initializer),
            ..
        } if matches!(ir.expr(*initializer), IrExpr::Const(IrConst::Null))
    ));
    assert!(ir.exprs.iter().any(
        |expression| matches!(expression, IrExpr::LateinitCheck { name, .. } if name == "value")
    ));
}

#[test]
fn uninitialized_array_construction_is_a_direct_common_ir_value() {
    let ir = lower_single_source(
        "fun make(): IntArray = IntArray(5)\n",
        "DirectArrayConstruction",
    );
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::NewArray { .. }))
            .count(),
        1
    );
    assert!(!ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            IrExpr::Variable {
                ty,
                init: Some(value),
                named: false,
                ..
            } if ty.obj_parts().is_some_and(|(name, _)| name.render() == "kotlin/IntArray")
                && matches!(ir.expr(*value), IrExpr::NewArray { .. })
        )
    }));
}

#[test]
fn immutable_local_array_loop_reads_the_source_value_slot() {
    let ir = lower_single_source(
        "fun sum(): Int { val values = IntArray(5); var sum = 0; for (value in values) sum += value; return sum }\n",
        "StableArrayLoop",
    );
    let declaration = ir
        .value_names
        .iter()
        .find_map(|(expression, name)| (name == "values").then_some(*expression))
        .expect("named source array declaration");
    let IrExpr::Variable {
        index: source_slot, ..
    } = ir.expr(declaration)
    else {
        panic!("source array must lower to a variable")
    };
    let size_receiver = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver: Some(receiver),
                ..
            } if let Callee::Intrinsic {
                operation: IrIntrinsic::ArraySize,
                ..
            } = &**call_callee =>
            {
                Some(*receiver)
            }
            _ => None,
        })
        .expect("array-size operation");
    assert!(matches!(ir.expr(size_receiver), IrExpr::GetValue(slot) if slot == source_slot));
    assert!(!ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            IrExpr::Variable {
                init: Some(value),
                named: false,
                ..
            } if matches!(ir.expr(*value), IrExpr::GetValue(slot) if slot == source_slot)
        )
    }));
}

/// fir2ir holds an elvis's left side in a temporary of its own (nullable) type even over a safe
/// call with a non-null selector; the JVM's bytecode passes, not common lowering, decide whether
/// the boxed value and its null check survive.
#[test]
fn an_elvis_over_a_safe_call_holds_the_nullable_value_in_its_own_temporary() {
    let ir = lower_single_source(
        "fun length(value: String?): Int = value?.length ?: -1\n",
        "SafeCallElvis",
    );
    let temporaries = ir
        .exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Variable {
                    ty,
                    named: false,
                    ..
                } if *ty == Ty::nullable(Ty::Int)
            )
        })
        .count();
    assert_eq!(temporaries, 1);
}

#[test]
fn sibling_member_properties_keep_checked_identities_until_backend_realization() {
    let ir = lower_source_from_set(
        &[
            (
                "class Label(val text: String)\n\
                 class Counter(var value: Int, val label: Label)\n\
                 class GenericBox<T>(val item: T)\n",
                "Declarations",
            ),
            (
                "fun update(counter: Counter): Int {\n\
                 \x20 val before = counter.value\n\
                 \x20 counter.value = before + 1\n\
                 \x20 return counter.value\n\
                 }\n\
                 fun label(counter: Counter): String = counter.label.text\n\
                 fun item(box: GenericBox<String>): String = box.item\n",
                "Uses",
            ),
        ],
        1,
    );

    let property = |target: &crate::fir::PropertyId| {
        ir.referenced_module_properties
            .get(target)
            .expect("referenced sibling property declaration")
    };
    let value_reads = ir
        .exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Checked(operation) if matches!(
                    &**operation,
                    IrCheckedOperation::PropertyRead { target, .. }
                        if property(target).owner.is_some_and(|owner| owner.matches("Counter"))
                            && property(target).name == "value"
                )
            )
        })
        .count();
    let value_writes = ir
        .exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Checked(operation) if matches!(
                    &**operation,
                    IrCheckedOperation::PropertyWrite { target, .. }
                        if property(target).owner.is_some_and(|owner| owner.matches("Counter"))
                            && property(target).name == "value"
                )
            )
        })
        .count();
    assert_eq!(value_reads, 2);
    assert_eq!(value_writes, 1);

    for (owner, name) in [("Counter", "label"), ("Label", "text")] {
        assert!(ir.exprs.iter().any(|expression| {
            matches!(
                expression,
                IrExpr::Checked(checked_op)
                    if matches!(&**checked_op, IrCheckedOperation::PropertyRead { target, .. } if property(target).owner.is_some_and(|candidate| candidate.matches(owner))
                        && property(target).name == name))
        }));
    }
    let generic_operation = ir
        .exprs
        .iter()
        .enumerate()
        .find_map(|(operation, expression)| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyRead {
                    target,
                    substitutions,
                    ..
                } = &**checked_op
                    && property(target)
                        .owner
                        .is_some_and(|owner| owner.matches("GenericBox"))
                    && property(target).name == "item" =>
            {
                Some((operation as u32, target, substitutions))
            }
            _ => None,
        });
    let (generic_operation, generic_target, generic_substitutions) =
        generic_operation.expect("generic sibling property read");
    assert!(property(generic_target).ty.mentions_ty_param());
    assert!(generic_substitutions.is_empty());
    assert!(ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            IrExpr::TypeOp {
                arg,
                type_operand: Ty::String,
                ..
            } if *arg == generic_operation
        )
    }));
    assert!(!ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            IrExpr::PropertyRead { .. } | IrExpr::PropertyWrite { .. }
        )
    }));
    assert!(ir.property_accessor_jvm_realizations.is_empty());
}

#[test]
fn disabled_assertion_drops_its_unlowered_operand_graph() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(7));
    let condition = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Boolean),
        kind: FirExprKind::Constant(FirConstant::Boolean(false)),
    });
    let assertion = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Unit),
        kind: FirExprKind::Call(FirCall {
            target: FirCallTarget::Intrinsic {
                operation: FirIntrinsic::Assert {
                    mode: crate::types::AssertionMode::AlwaysDisabled,
                },
                receiver: None,
                parameters: Box::new([resolved(Ty::Boolean)]),
                result: resolved(Ty::Unit),
            },
            dispatch_receiver: None,
            extension_receiver: None,
            parameter_types: Box::new([resolved(Ty::Boolean)]),
            arguments: Box::new([FirCallArgument::Expression {
                parameter: 0,
                value: condition,
                conversion: None,
            }]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        }),
    });
    let root = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(assertion),
    });
    body.push_root(root);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    assert_eq!(
        ir.exprs.len(),
        1,
        "the disabled condition must not be lowered"
    );
    assert!(matches!(
        ir.expr(lowered.roots[0]),
        IrExpr::Call {
            callee: call_callee,
            dispatch_receiver: None,
            args,
        } if matches!(&**call_callee, Callee::Intrinsic {
                operation: IrIntrinsic::Assert {
                    mode: crate::types::AssertionMode::AlwaysDisabled,
                },
                ret: Ty::Unit,
            } if args.is_empty())));
}

#[test]
fn annotation_class_retention_crosses_the_consuming_fir_boundary() {
    let ir = lower_single_source("annotation class Mark\n", "AnnotationPolicy");
    let mark = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Mark"))
        .expect("annotation class skeleton");

    assert!(mark.is_annotation);
    assert_eq!(
        mark.annotation_retention,
        Some(crate::types::AnnotationRetention::Default)
    );
}

#[test]
fn generic_cast_null_check_follows_the_checked_type_parameter_bound() {
    let ir = lower_single_source(
        "fun <E> nullableBound(value: Any?): E = value as E\n\
         fun <E : Any> nonNullBound(value: Any?): E = value as E\n",
        "GenericCasts",
    );
    let casts = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::TypeOp {
                op, type_operand, ..
            } => type_operand.ty_param_bound().map(|bound| (*op, bound)),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(
        casts,
        vec![
            (IrTypeOp::Cast, Ty::nullable(Ty::obj("kotlin/Any"))),
            (IrTypeOp::CastNonNull, Ty::obj("kotlin/Any")),
        ]
    );
}

#[test]
fn nullable_type_test_expands_from_its_checked_target() {
    let ir = lower_single_source(
        "fun acceptsNull(value: Any?): Boolean = value is String?\n",
        "NullableTypeTest",
    );

    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::TypeOp {
            op: IrTypeOp::InstanceOf,
            type_operand,
            ..
        } if matches!(type_operand.kind(), TyKind::Obj(..))
    )));
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::PrimitiveBinOp {
            op: IrBinOp::RefEq,
            ..
        }
    )));
    // kotlinc's `oror`: a plain `when` answering `true` for `null`, else the instance test.
    assert!(ir.exprs.iter().any(|expression| match expression {
        IrExpr::When { branches, .. } => matches!(
            branches.as_slice(),
            [(Some(null_test), when_null), (None, instance_test)]
                if matches!(ir.expr(*null_test), IrExpr::PrimitiveBinOp { op: IrBinOp::RefEq, .. })
                    && matches!(ir.expr(*when_null), IrExpr::Const(IrConst::Boolean(true)))
                    && matches!(ir.expr(*instance_test), IrExpr::TypeOp { op: IrTypeOp::InstanceOf, .. })
        ),
        _ => false,
    }));
    assert!(!ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::TypeOp {
            op: IrTypeOp::InstanceOf,
            type_operand,
            ..
        } if type_operand.is_nullable()
    )));
}

#[test]
fn generic_member_set_forms_share_the_checked_declaration_boundary() {
    let ir = lower_single_source(
        "class Generic<T> { operator fun set(index: Int, value: T) {} }\n\
         fun update(target: Generic<Int>) { target.set(0, 1); target[0] = 1 }\n",
        "GenericSet",
    );
    let generic_boundaries = ir
        .exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    type_operand,
                    ..
                } if type_operand.is_ty_param()
            )
        })
        .count();

    assert_eq!(
        generic_boundaries, 2,
        "direct and indexed set must both cross the selected generic declaration boundary"
    );
}

#[test]
fn checked_call_keeps_stable_target_and_final_argument_mapping() {
    let declaration = DeclarationId::from_raw(3);
    let callable = CallableId::from_raw(9);
    let array_ty = Ty::obj("kotlin/IntArray");
    let mut index = ResolvedModuleIndex::default();
    index
        .publish_signature(declaration, [Ty::Int, Ty::String, array_ty], Ty::Long)
        .unwrap();
    index.publish_function(callable, declaration, "selected", false);

    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(4));
    let value = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(7)),
    });
    let vararg_value = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(8)),
    });
    let call = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Long),
        kind: FirExprKind::Call(FirCall {
            target: callable.into(),
            dispatch_receiver: None,
            extension_receiver: None,
            parameter_types: Box::new([
                resolved(Ty::Int),
                resolved(Ty::String),
                resolved(array_ty),
            ]),
            arguments: Box::new([
                FirCallArgument::Expression {
                    parameter: 0,
                    value,
                    conversion: None,
                },
                FirCallArgument::Default {
                    parameter: 1,
                    origin,
                },
                FirCallArgument::Vararg {
                    parameter: 2,
                    origin,
                    elements: Box::new([FirVarargElement {
                        value: vararg_value,
                        spread: false,
                        conversion: None,
                    }]),
                },
            ]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        }),
    });
    let statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(call),
    });
    body.push_root(statement);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &index, &mut ir).unwrap();
    let IrExpr::Checked(checked_op) = ir.expr(lowered.roots[0]) else {
        panic!("checked source call must remain a stable semantic operation")
    };
    let IrCheckedOperation::Call {
        target, arguments, ..
    } = &**checked_op
    else {
        panic!("checked source call must remain a stable semantic operation")
    };
    assert_eq!(*target, callable);
    assert!(matches!(
        arguments.as_slice(),
        [
            IrCheckedArgument::Expression {
                parameter: 0,
                value: 0,
                ..
            },
            IrCheckedArgument::Default { parameter: 1 },
            IrCheckedArgument::Vararg {
                parameter: 2,
                array_type,
                elements,
                ..
            }
        ] if *array_type == Ty::obj("kotlin/IntArray") && elements == &vec![(1, false)]
    ));
}

#[test]
fn external_default_call_keeps_only_supplied_common_operands() {
    let origin = OriginId::from_raw(0);
    let declaration = ExternalCallableId::from_raw(24);
    let mut body = FirBody::new(BodyOwnerId::from_raw(4));
    let supplied = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::String),
        kind: FirExprKind::Constant(FirConstant::String("K".into())),
    });
    let call = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::String),
        kind: FirExprKind::Call(FirCall {
            target: FirCallTarget::External {
                declaration,
                singleton_dispatch: None,
                default_provider: None,
                receiver: None,
                declared_receiver: None,
                declaring_receiver: None,
                parameters: Box::new([resolved(Ty::Int), resolved(Ty::String)]),
                declared_parameters: None,
                inline_modifiers: Box::new([]),
                result: resolved(Ty::String),
                declared_result: None,
                overridden_results: Box::new([]),
                suspend: false,
                inline: crate::libraries::InlineKind::None,
                inline_plan: None,
                extension_receiver_parameter: None,
                semantic_role: None,
                intrinsic_const: false,
                numeric_unary: None,
                overridden_declarations: Box::new([]),
            },
            dispatch_receiver: None,
            extension_receiver: None,
            parameter_types: Box::new([resolved(Ty::Int), resolved(Ty::String)]),
            arguments: Box::new([
                FirCallArgument::Default {
                    parameter: 0,
                    origin,
                },
                FirCallArgument::Expression {
                    parameter: 1,
                    value: supplied,
                    conversion: None,
                },
            ]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        }),
    });
    let statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(call),
    });
    body.push_root(statement);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    assert!(matches!(
        ir.expr(lowered.roots[0]),
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, Callee::External {
                target,
                defaults,
                ..
            } if *target == declaration && defaults == &[0] && args.len() == 1)));
}

#[test]
fn external_property_function_reference_is_materialized_without_lookup() {
    let origin = OriginId::from_raw(0);
    let property = crate::fir::ExternalPropertyId::from_raw(17);
    let target = FirPropertyReferenceTarget::External {
        reflection_owner: Some(resolved(Ty::String)),
        getter: Box::new(FirPropertyTarget::External {
            dispatch_type: None,
            property,
            receiver: Some(resolved(Ty::String)),
            parameters: Box::new([]),
            result: resolved(Ty::Int),
            extension_receiver_parameter: None,
            dispatch: crate::fir::FirPropertyDispatch::Ordinary,

            metadata_constant_read: false,
            semantic_role: None,
        }),
        setter: None,
        extension_receiver: false,
        property_type: resolved(Ty::Int),
        setter_substitutions: Box::new([]),
    };
    let mut body = FirBody::new(BodyOwnerId::from_raw(4));
    let receiver = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::String),
        kind: FirExprKind::Constant(FirConstant::String("Kotlin".into())),
    });
    let reference = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::from(TyKind::Fun(crate::types::intern_fnsig(
            crate::types::FnSig {
                params: vec![],
                ret: Ty::Int,
                context_count: 0,
                has_receiver: false,
                suspend: false,
                annotations: Vec::new(),
            },
        )))),
        kind: FirExprKind::PropertyReference {
            target: target.clone(),
            function_type: resolved(Ty::from(TyKind::Fun(crate::types::intern_fnsig(
                crate::types::FnSig {
                    params: vec![],
                    ret: Ty::Int,
                    context_count: 0,
                    has_receiver: false,
                    suspend: false,
                    annotations: Vec::new(),
                },
            )))),
            reflective: false,
            binding: crate::fir::FirCallableReferenceBinding::Bound,
            dispatch_receiver: Some(FirReceiver {
                value: receiver,
                conversion: None,
            }),
            extension_receiver: None,
            context_arguments: Box::default(),
            mutable: false,
            substitutions: Box::new([]),
            adaptation: None,
        },
    });
    let root = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(reference),
    });
    body.push_root(root);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    let IrExpr::CallableReference(reference) = ir.expr(lowered.roots[0]) else {
        panic!("function-typed external property reference must become a callable reference")
    };
    let crate::ir::IrCallableReferenceTarget::Property(property_reference) = &reference.target
    else {
        panic!("the reference must keep its checked property target")
    };
    assert!(matches!(
        &property_reference.target,
        FirPropertyReferenceTarget::External { getter, .. }
            if matches!(**getter, FirPropertyTarget::External { property: selected, .. } if selected == property)
    ));
    assert!(!property_reference.bound_extension_receiver);
    assert!(reference.captures.is_empty());
    assert!(matches!(
        reference.bound_receiver.map(|receiver| ir.expr(receiver)),
        Some(IrExpr::Const(IrConst::String(_)))
    ));
    assert!(ir
        .callable_reference_inline_template(lowered.roots[0])
        .is_some());
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Checked(checked_op)
            if matches!(&**checked_op, IrCheckedOperation::ExternalPropertyRead { target, .. } if *target == property))));
}

#[test]
fn external_member_extension_property_uses_published_receiver_coordinate() {
    let origin = OriginId::from_raw(0);
    let property = crate::fir::ExternalPropertyId::from_raw(23);
    let classifier = crate::types::type_name("dependency/C");
    let dispatch_ty = Ty::obj_name(classifier);
    let mut body = FirBody::new(BodyOwnerId::from_raw(5));
    let dispatch = body.add_expr(FirExpr {
        origin,
        ty: resolved(dispatch_ty),
        kind: FirExprKind::SingletonValue { classifier },
    });
    let extension = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(5)),
    });
    let read = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::String),
        kind: FirExprKind::PropertyRead {
            target: FirPropertyTarget::External {
                dispatch_type: None,
                property,
                receiver: Some(resolved(dispatch_ty)),
                parameters: Box::new([resolved(Ty::Int)]),
                result: resolved(Ty::String),
                extension_receiver_parameter: Some(0),
                dispatch: crate::fir::FirPropertyDispatch::Ordinary,

                metadata_constant_read: false,
                semantic_role: None,
            },
            dispatch_receiver: Some(FirReceiver {
                value: dispatch,
                conversion: None,
            }),
            extension_receiver: Some(FirReceiver {
                value: extension,
                conversion: None,
            }),
            context_arguments: Box::new([]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        },
    });
    let statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(read),
    });
    body.push_root(statement);

    let mut ir = IrFile::default();
    lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();

    let accesses = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    parameters,
                    receiver,
                    arguments,
                    ..
                } = &**checked_op
                    && *target == property =>
            {
                Some((parameters, receiver, arguments))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(accesses.len(), 1);
    let (parameters, dispatch_receiver, arguments) = accesses[0];
    assert_eq!(parameters.as_slice(), &[Ty::Int]);
    assert!(dispatch_receiver.is_some());
    assert_eq!(arguments.len(), 1);
}

#[test]
fn external_super_property_dispatch_survives_common_lowering() {
    let origin = OriginId::from_raw(0);
    let property = crate::fir::ExternalPropertyId::from_raw(24);
    let owner = crate::types::type_name("dependency/Base");
    let receiver_ty = Ty::obj("dependency/Derived");
    let mut body = FirBody::new(BodyOwnerId::from_raw(6));
    let receiver = body.add_expr(FirExpr {
        origin,
        ty: resolved(receiver_ty),
        kind: FirExprKind::Constant(FirConstant::Null),
    });
    let read = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::PropertyRead {
            target: FirPropertyTarget::External {
                dispatch_type: None,
                property,
                receiver: Some(resolved(receiver_ty)),
                parameters: Box::new([]),
                result: resolved(Ty::Int),
                extension_receiver_parameter: None,
                dispatch: crate::fir::FirPropertyDispatch::Super {
                    owner,
                    interface: false,
                },

                metadata_constant_read: false,
                semantic_role: None,
            },
            dispatch_receiver: Some(FirReceiver {
                value: receiver,
                conversion: None,
            }),
            extension_receiver: None,
            context_arguments: Box::new([]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        },
    });
    let statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(read),
    });
    body.push_root(statement);

    let mut ir = IrFile::default();
    lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();

    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::ExternalPropertyRead {
            target,
            dispatch: crate::ir::IrPropertyDispatch::Super {
                owner: selected_owner,
                interface: false,
            },
            receiver: Some(_),
            ..
        } if *target == property && *selected_owner == owner))));
}

#[test]
fn consuming_sink_realizes_positional_same_file_calls_without_checked_wrappers() {
    let ir = lower_single_source(
        "fun selected(value: Int): Int = value\n\
         fun caller(): Int = selected(7)\n",
        "Calls",
    );
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Local { .. } if args.len() == 1))));
    assert!(!ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));
}

#[test]
fn consuming_sink_realizes_positional_same_file_member_calls() {
    let ir = lower_single_source(
        "class Counter { fun add(value: Int): Int = value }\n\
         fun caller(counter: Counter): Int = counter.add(7)\n",
        "MemberCalls",
    );
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::MethodCall { args, .. } if args.len() == 1
    )));
    assert!(!ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));
}

#[test]
fn positional_member_call_keeps_its_receiver_direct() {
    let ir = lower_single_source(
        "class C {\n    val value = \"x\"\n    fun length(): Int = value.length\n}\n",
        "DirectReceiver",
    );
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::PropertyRead { .. })
    )));
    assert!(
        !ir.exprs
            .iter()
            .any(|expression| matches!(expression, IrExpr::Variable { named: false, .. })),
        "an already ordered receiver-only call must not manufacture a temporary"
    );
}

#[test]
fn suspending_call_operand_stays_a_direct_constructor_argument() {
    let ir = lower_single_source(
        "class Pair(val first: Int, val second: Int)\n\
         suspend fun next(): Int = 2\n\
         suspend fun make(): Pair = Pair(1, next())\n",
        "SuspendingOperand",
    );
    let next = ir
        .functions
        .iter()
        .position(|function| function.name == "next")
        .expect("suspend callee") as u32;
    let call = ir
        .exprs
        .iter()
        .position(|expression| {
            matches!(
                expression,
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if matches!(&**call_callee, crate::ir::Callee::Local { function, .. } if *function == next))
        })
        .expect("checked suspend call") as u32;
    // kotlinc keeps `1` on the stack across the suspension (its FixStack saves and restores it),
    // so the suspending operand is passed in place rather than through a temporary.
    assert!(
        !ir.exprs.iter().any(|expression| matches!(
            expression,
            IrExpr::Variable {
                init: Some(initializer),
                named: false,
                ..
            } if *initializer == call
        )),
        "a suspending operand must not be materialized into a temporary"
    );
    let constructions = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::New { internal, args, .. } if *internal == crate::types::type_name("Pair") => {
                Some(args.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(constructions.len(), 1, "one Pair construction");
    let arguments = &constructions[0];
    assert_eq!(arguments.len(), 2);
    assert!(matches!(
        ir.expr(arguments[0]),
        IrExpr::Const(crate::ir::IrConst::Int(1))
    ));
    assert_eq!(
        arguments[1], call,
        "the suspend call is the second argument itself"
    );
}

#[test]
fn same_file_named_call_spills_in_source_order_before_parameter_reordering() {
    let ir = lower_single_source(
        "fun one(): Int = 1\n\
         fun two(): Int = 2\n\
         fun selected(left: Int, right: Int): Int = left\n\
         fun caller(): Int = selected(right = two(), left = one())\n",
        "NamedCalls",
    );
    let selected = ir
        .functions
        .iter()
        .position(|function| function.name == "selected")
        .unwrap() as u32;
    let (wrapper, call) = ir
        .exprs
        .iter()
        .enumerate()
        .find_map(|(wrapper, expression)| {
            let IrExpr::Block {
                stmts,
                value: Some(call),
            } = expression
            else {
                return None;
            };
            matches!(
                ir.expr(*call),
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if matches!(&**call_callee, crate::ir::Callee::Local { function: target, .. } if *target == selected))
            .then_some((wrapper as u32, (*call, stmts.clone())))
        })
        .expect("named call normalization block");
    let (_, statements) = call;
    assert_eq!(statements.len(), 2);
    let initializers = statements
        .iter()
        .map(|statement| match ir.expr(*statement) {
            IrExpr::Variable {
                init: Some(initializer),
                ..
            } => match ir.expr(*initializer) {
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if let crate::ir::Callee::Local {
                    function: target, ..
                } = &**call_callee =>
                {
                    ir.functions[*target as usize].name.as_str()
                }
                other => panic!("unexpected named argument initializer: {other:?}"),
            },
            other => panic!("unexpected named argument spill: {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(initializers, ["two", "one"]);
    let IrExpr::Block {
        value: Some(call), ..
    } = ir.expr(wrapper)
    else {
        unreachable!()
    };
    let IrExpr::Call { args, .. } = ir.expr(*call) else {
        unreachable!()
    };
    let slots = args
        .iter()
        .map(|argument| match ir.expr(*argument) {
            IrExpr::GetValue(slot) => *slot,
            other => panic!("unexpected normalized argument: {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(slots, [1, 0]);
}

#[test]
fn same_file_defaults_and_varargs_are_semantic_before_backend_emission() {
    let defaults = lower_single_source(
        "fun selected(left: Int = 1, right: Int = 2): Int = left\n\
         fun caller(): Int = selected(right = 7)\n",
        "DefaultCalls",
    );
    assert!(defaults.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::LocalWithDefaults { defaults, .. } if defaults.as_ref() == [0] && args.len() == 1))));
    assert!(!defaults
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));

    let varargs = lower_single_source(
        "fun selected(vararg values: Int): Int = values[0]\n\
         fun caller(): Int = selected(1, 2)\n",
        "VarargCalls",
    );
    assert!(varargs.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Vararg { elements, spreads, .. }
            if elements.len() == 2 && spreads == &vec![false, false]
    )));
    assert!(!varargs
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));
}

#[test]
fn same_file_generic_and_extension_calls_consume_semantic_substitutions_and_receiver_placement() {
    let generic = lower_single_source(
        "fun <T> identity(value: T): T = value\n\
         fun caller(): String = identity(\"ok\")\n",
        "GenericCalls",
    );
    assert!(generic.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Local { .. } if args.len() == 1))));
    assert!(!generic
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));

    let extension = lower_single_source(
        "fun Int.selected(value: Int): Int = this + value\n\
         fun caller(): Int = 1.selected(2)\n",
        "ExtensionCalls",
    );
    let extension_function = extension
        .functions
        .iter()
        .position(|function| function.name == "selected")
        .unwrap() as u32;
    assert!(extension
        .extension_receiver_fns
        .contains(&extension_function));
    assert!(extension.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Local { function: target, .. } if *target == extension_function && args.len() == 2))));
    assert!(!extension
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::Call { .. }))));
}

#[test]
fn abstract_member_extension_property_keeps_bodyless_accessors_and_override_dispatch() {
    let ir = lower_single_source(
        "interface Base {\n\
             val Int.a: String\n\
         }\n\
         class A : Base {\n\
             override val Int.a: String get() = \"K\"\n\
             fun read(): String = 1.a\n\
         }\n\
         fun box(): String = A().read()\n",
        "MemberExtensionOverride",
    );

    let base = crate::types::type_name("Base");
    let implementation = crate::types::type_name("A");
    let base_property = &ir.member_ext_props[&base][0];
    let implementation_property = &ir.member_ext_props[&implementation][0];
    assert!(base_property.is_abstract);
    assert!(ir.functions[base_property.getter as usize].body.is_none());
    assert_eq!(
        ir.functions[base_property.getter as usize].params,
        [Ty::Int]
    );
    assert!(!implementation_property.is_abstract);
    assert!(ir.functions[implementation_property.getter as usize]
        .body
        .is_some());
    let (target, dispatch_receiver, extension_receiver) = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    substitutions,
                } = &**checked_op
                    && dispatch_receiver.is_some()
                    && extension_receiver.is_some()
                    && context_arguments.is_empty()
                    && substitutions.is_empty() =>
            {
                Some((*target, *dispatch_receiver, *extension_receiver))
            }
            _ => None,
        })
        .expect(
            "member extension read must retain its checked property identity and both receivers",
        );
    assert!(dispatch_receiver.is_some());
    assert!(extension_receiver.is_some());
    let property = &ir.referenced_module_properties[&target];
    assert_eq!(property.owner, Some(implementation));
    assert_eq!(property.name, "a");
    assert_eq!(property.extension_receiver, Some(Ty::Int));
    assert_eq!(property.ty, Ty::String);
}

#[test]
fn member_extension_generic_signatures_keep_the_extension_receiver_parameter() {
    let ir = lower_single_source(
        "class Scope<T>(private val value: T) {\n\
             fun String.forwardedFunction(): T = value\n\
             val String.forwardedProperty: T get() = value\n\
         }\n",
        "MemberExtensionGenericSignature",
    );

    let function = ir
        .functions
        .iter()
        .position(|function| function.name == "forwardedFunction")
        .expect("member extension function") as u32;
    assert_eq!(
        ir.member_semantic_sigs.get(&function),
        Some(&(vec![Ty::String], ir.functions[function as usize].ret)),
    );

    let owner = crate::types::type_name("Scope");
    let property = &ir.member_ext_props[&owner][0];
    assert_eq!(property.receiver, Ty::String);
    assert_eq!(
        ir.member_semantic_sigs.get(&property.getter),
        Some(&(vec![Ty::String], property.ty)),
    );
}

#[test]
fn an_invoked_extension_access_calls_the_function_value_with_its_receiver() {
    let ir = lower_single_source(
        "class A\n\
         val action: Any.() -> String = { \"OK\" }\n\
         fun box(): String = A().(action)()\n",
        "ExtensionBinding",
    );
    assert!(
        !ir.functions
            .iter()
            .any(|function| function.name.starts_with("$fir_extension_bind_")),
        "an invoked binding needs no bound wrapper"
    );
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::InvokeFunction { args, params, ret, .. }
            if args.len() == 1 && params == &vec![Ty::obj("kotlin/Any")] && *ret == Ty::String
    )));
}

#[test]
fn local_function_is_lifted_once_and_receives_its_checked_capture() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(4));
    let captured = body.allocate_local_value();
    let callable = body.allocate_local_callable();
    let four = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(4)),
    });
    let declaration = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Local {
            target: captured,
            ty: resolved(Ty::Int),
            mutable: false,
            lateinit: false,
            deferred: false,
            initializer: Some(four),
            conversion: None,
        },
    });
    body.push_root(declaration);

    let mut nested = FirBody::new_local(body.owner(), callable);
    nested.set_debug_name("capturing");
    nested.set_result_type(resolved(Ty::Int));
    nested.set_implicit_return();
    nested.add_capture(FirCapture {
        origin,
        enclosing_depth: 0,
        source: crate::fir::FirCaptureSource::Value(captured),
        ty: resolved(Ty::Int),
        shared_cell: false,
    });
    let read = nested.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::CapturedValueRead {
            enclosing_depth: 0,
            source: captured,
        },
    });
    let nested_root = nested.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(read),
    });
    nested.push_root(nested_root);
    let local_function = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::LocalFunction {
            declaration: crate::fir::BodyLocalCallableDeclarationId::new(body.owner(), 0),
            callable,
            suspend: false,
            operator: false,
            tailrec: false,
            body: Box::new(nested),
        },
    });
    body.push_root(local_function);

    let call = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::LocalCall {
            target: FirLocalCallableRef {
                body_depth: 0,
                callable,
                declaration: Some(crate::fir::BodyLocalCallableDeclarationId::new(
                    body.owner(),
                    0,
                )),
                external_capture_arguments: None,
            },
            extension_receiver: None,
            arguments: Box::new([]),
            parameter_types: Box::new([]),
            type_arguments: Box::new([]),
        },
    });
    let call_statement = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(call),
    });
    body.push_root(call_statement);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();

    assert_eq!(ir.functions.len(), 1);
    assert!(ir.functions[0].name.starts_with("capturing$fir_"));
    assert_eq!(ir.functions[0].params, vec![Ty::Int]);
    assert!(ir.functions[0].body.is_some());
    let IrExpr::Call {
        callee: call_callee,
        args,
        ..
    } = ir.expr(lowered.roots[2])
    else {
        panic!("local call must retain its lifted function and bound environment")
    };
    let crate::ir::Callee::Local { function, .. } = &**call_callee else {
        panic!("local call must retain its lifted function and bound environment")
    };
    assert_eq!(*function, 0);
    assert!(
        matches!(args.as_slice(), [capture] if matches!(ir.expr(*capture), IrExpr::GetValue(0)))
    );
}

#[test]
fn consuming_sink_preserves_mutable_capture_as_shared_cell_operations() {
    let source = r#"
        fun outer(): Int {
            var value = 1
            fun bump(): Int {
                value = value + 1
                return value
            }
            return bump()
        }
    "#;
    let ir = lower_single_source(source, "MutableCapture");

    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefNew { elem: Ty::Int, .. })));
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefGet { elem: Ty::Int, .. })));
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefSet { elem: Ty::Int, .. })));
    assert_eq!(
        ir.shared_capture_parameters
            .values()
            .copied()
            .collect::<Vec<_>>(),
        [Ty::Int]
    );
}

#[test]
fn consuming_sink_boxes_a_mutable_destructure_capture() {
    let ir = lower_single_source(
        r#"
            class Box {
                operator fun component1(): Int = 1
            }
            fun outer(): Int {
                var (value) = Box()
                val bump = { value = value + 1 }
                bump()
                return value
            }
        "#,
        "MutableDestructureCapture",
    );

    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefNew { elem: Ty::Int, .. })));
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefGet { elem: Ty::Int, .. })));
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::RefSet { elem: Ty::Int, .. })));
}

#[test]
fn checked_local_suspend_modifier_reaches_common_ir() {
    let ir = lower_single_source(
        r#"
            suspend fun outer(): String {
                suspend fun local(): String = "OK"
                return local()
            }
        "#,
        "LocalSuspend",
    );

    let local = ir
        .functions
        .iter()
        .position(|function| function.name.starts_with("local$fir_"))
        .expect("lifted local suspend function") as u32;
    assert!(
        ir.suspend_funs.contains(&local),
        "checked local suspend semantics must reach the target CPS pass"
    );
}

#[test]
fn local_default_call_keeps_semantic_omission_without_abi_placeholders() {
    let ir = lower_single_source(
        r#"
            fun outer(): Int {
                val base = 1
                fun selected(left: Int = base, right: Int = 2): Int = left + right
                return selected(right = 4)
            }
        "#,
        "LocalDefaults",
    );

    let selected = ir
        .functions
        .iter()
        .position(|function| function.name.starts_with("selected$fir_"))
        .expect("lifted local function") as u32;
    let defaults = ir.param_defaults(selected).expect("local defaults");
    assert_eq!(defaults.len(), 3, "capture plus two declared parameters");
    assert!(defaults[0].is_none());
    assert!(defaults[1].is_some());
    assert!(defaults[2].is_some());
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::LocalWithDefaults {
                function,
                defaults, ..
            } if *function == selected
            && defaults.as_ref() == [1]
            && args.len() == 2))));
    assert!(ir
        .exprs
        .iter()
        .all(|expression| !matches!(expression, IrExpr::Checked(_))));
}

#[test]
fn local_vararg_call_materializes_array_at_checked_parameter_slot() {
    let ir = lower_single_source(
        r#"
            fun outer(): Int {
                fun sum(vararg values: Int): Int = values[0] + values[1]
                return sum(1, 2)
            }
        "#,
        "LocalVararg",
    );

    let sum = ir
        .functions
        .iter()
        .position(|function| function.name.starts_with("sum$fir_"))
        .expect("lifted local vararg target") as u32;
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Local { function, .. } if *function == sum
            && matches!(args.as_slice(), [array]
                if matches!(ir.expr(*array), IrExpr::Vararg { elements, .. } if elements.len() == 2))))));
}

#[test]
fn local_extension_call_materializes_selected_receiver_slot() {
    let ir = lower_single_source(
        r#"
            fun outer(): String {
                fun String.tag(suffix: String): String = this + suffix
                return "O".tag("K")
            }
        "#,
        "LocalExtension",
    );

    let tag = ir
        .functions
        .iter()
        .position(|function| function.name.starts_with("tag$fir_"))
        .expect("lifted local extension target") as u32;
    assert_eq!(ir.functions[tag as usize].params, [Ty::String, Ty::String]);
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            args,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Local { function, .. } if *function == tag && args.len() == 2))));
}

#[test]
fn transitive_mutable_capture_reaches_the_innermost_local_function() {
    let ir = lower_single_source(
        r#"
            fun outer(): Int {
                var value = 1
                fun middle(): Int {
                    fun inner(): Int {
                        value++
                        return value
                    }
                    return inner()
                }
                return middle()
            }
        "#,
        "TransitiveCapture",
    );

    assert_eq!(ir.shared_capture_parameters.len(), 2);
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::RefSet { elem: Ty::Int, .. }))
            .count(),
        1
    );
}

#[test]
fn constructor_call_keeps_semantic_omission_without_placeholder() {
    let ir = lower_single_source(
        "class Pair(val left: String = \"O\", val right: String)\n\
         fun make(): Pair = Pair(right = \"K\")\n",
        "SemanticConstructorDefaults",
    );

    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::New {
            internal,
            args,
            defaults,
            default_prefix_count: 0,
            ..
        } if internal.matches("Pair") && defaults.as_ref() == [0] && args.len() == 1
    )));
}

#[test]
fn interface_property_accessors_share_source_order_with_functions() {
    let ir = lower_single_source(
        "interface PropFirstI {\n\
             val answer: Int get() = 42\n\
             fun echo(value: String): String = value\n\
             val tail: Int get() = 7\n\
         }\n",
        "PropFirst",
    );
    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name_matches("PropFirstI"))
        .expect("checked interface class");
    let published = class
        .methods
        .iter()
        .map(|function| {
            (
                ir.functions[*function as usize].name.as_str(),
                ir.facts(*function)
                    .source_order
                    .as_ref()
                    .copied()
                    .expect("every declared member must retain source order"),
            )
        })
        .collect::<Vec<_>>();
    let order = |name| {
        published
            .iter()
            .find_map(|(candidate, order)| (*candidate == name).then_some(*order))
            .unwrap_or_else(|| panic!("missing {name}: {published:?}"))
    };
    assert!(order("getAnswer") < order("echo"), "{published:?}");
    assert!(order("echo") < order("getTail"), "{published:?}");
}

#[test]
fn abstract_member_properties_publish_their_exact_accessor_functions() {
    let ir = lower_single_source(
        "interface AbstractProperties {\n\
             val answer: Int\n\
             var tail: String\n\
         }\n",
        "AbstractPropertyAccessors",
    );
    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name_matches("AbstractProperties"))
        .expect("checked interface class");
    let answer = class
        .properties
        .iter()
        .find(|property| property.name == "answer")
        .expect("answer property");
    let tail = class
        .properties
        .iter()
        .find(|property| property.name == "tail")
        .expect("tail property");

    let answer_getter = answer.getter.expect("abstract val getter identity");
    let tail_getter = tail.getter.expect("abstract var getter identity");
    let tail_setter = tail.setter.expect("abstract var setter identity");
    assert!(answer.setter.is_none());
    assert_eq!(
        class
            .methods
            .iter()
            .copied()
            .filter(|function| [answer_getter, tail_getter, tail_setter].contains(function))
            .collect::<Vec<_>>(),
        [answer_getter, tail_getter, tail_setter]
    );
    for function in [answer_getter, tail_getter, tail_setter] {
        assert!(ir.functions[function as usize].body.is_none());
    }
}

#[test]
fn consuming_lowering_retains_constructor_initialized_storage_read_by_custom_getter() {
    let ir = lower_single_source_with_jvm_stdlib(
        "class A {\n\
             val value: String\n\
                 get() = field + \"K\"\n\
             constructor(initial: String) { value = initial }\n\
         }\n",
        "ConstructorInitializedCustomGetter",
    );

    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("A"))
        .expect("class A");
    assert!(class.fields.iter().any(|field| field.name == "value"));
    assert!(class.properties.iter().any(|property| {
        property.name == "value" && property.backing_field.is_some() && property.getter.is_some()
    }));
}

#[test]
fn consuming_lowering_materializes_object_const_as_owned_static() {
    let ir = lower_single_source(
        "class Class { object Obj { const val Const = \"const\" } }\n",
        "ObjectConst",
    );

    let object = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Class$Obj"))
        .expect("nested object class");
    let (static_id, constant) = ir
        .statics
        .iter()
        .enumerate()
        .find(|(_, property)| property.name == "Const")
        .expect("object constant static");
    assert!(constant.is_const);
    assert_eq!(constant.owner, Some(object.fq_name));
    assert!(object.fields.iter().all(|field| field.name != "Const"));
    assert!(object
        .properties
        .iter()
        .all(|property| property.name != "Const"));
    assert_eq!(
        ir.declared_class_statics.get(&object.fq_name),
        Some(&vec![static_id as u32])
    );
}

#[test]
fn consuming_lowering_receives_folded_object_const_accesses() {
    let ir = lower_single_source(
        "object Left { const val marker = \"$\"; const val answer = \"1234$marker\" }\n\
         object Right { const val marker = \"$\"; const val answer = \"1234$marker\" }\n\
         fun read(): String {\n\
             if (Left.answer !== Right.answer) return \"bad\"\n\
             return \"OK\"\n\
         }\n",
        "ObjectConstRead",
    );

    assert!(ir.exprs.iter().all(|expression| !matches!(
        expression,
        IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::PropertyRead { .. })
    )));
    assert!(ir
        .exprs
        .iter()
        .all(|expression| !matches!(expression, IrExpr::SingletonValue { .. })));
    assert_eq!(
        ir.exprs
            .iter()
            .filter(|expression| matches!(
                expression,
                IrExpr::Const(IrConst::String(value)) if value.to_lossy() == "1234$"
            ))
            .count(),
        4,
        "the two declarations and both qualified reads should carry the folded payload",
    );
}

#[test]
fn consuming_lowering_preserves_class_literal_without_checked_placeholder() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(13));
    let value = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::String),
        kind: FirExprKind::Constant(FirConstant::String("value".to_string().into())),
    });
    let unbound = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::obj("kotlin/reflect/KClass")),
        kind: FirExprKind::ClassLiteral {
            classifier: Some(resolved(Ty::String)),
            value: None,
        },
    });
    let bound = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::obj("kotlin/reflect/KClass")),
        kind: FirExprKind::ClassLiteral {
            classifier: None,
            value: Some(value),
        },
    });
    for expression in [unbound, bound] {
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(expression),
        });
        body.push_root(statement);
    }
    let mut ir = IrFile::default();
    lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();

    let literals = ir
        .exprs
        .iter()
        .filter(|expression| matches!(expression, IrExpr::KClassLiteral { .. }))
        .count();
    assert_eq!(literals, 2);
}

#[test]
fn same_file_inline_call_specializes_reified_types_fixed_by_callable_argument() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun <T, R> generic(value: T): R = value as R\n\
         inline fun <reified T, reified R> inspect(\n\
             value: T, result: R, operation: (T) -> R\n\
         ) { T::class; R::class }\n\
         fun use() { inspect(\"value\", 1, ::generic) }\n",
        "ReifiedCallableArgument",
    );

    let classifiers = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::KClassLiteral {
                classifier: Some(classifier),
                ..
            } => Some(*classifier),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(classifiers.contains(&Ty::String), "{classifiers:?}");
    assert!(classifiers.contains(&Ty::Int), "{classifiers:?}");
}

#[test]
fn same_file_inline_call_normalizes_reified_function_type_class_literals() {
    let ir = lower_single_source_with_jvm_stdlib(
        "inline fun <reified T : Any> kclassOf() = T::class\n\
         fun use() {\n\
             kclassOf<(Int) -> Boolean>()\n\
             kclassOf<Int.(String, Int) -> Unit>()\n\
         }\n",
        "ReifiedFunctionTypeClassLiteral",
    );

    let classifiers = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::KClassLiteral {
                classifier: Some(classifier),
                ..
            } => classifier.obj_internal(),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        classifiers.contains(&crate::types::type_name("kotlin/Function1")),
        "{classifiers:?}"
    );
    assert!(
        classifiers.contains(&crate::types::type_name("kotlin/Function3")),
        "{classifiers:?}"
    );
}

#[test]
fn same_file_inline_call_specializes_reified_type_inside_nested_inline_lambda() {
    let ir = lower_single_source_with_jvm_stdlib(
        "inline fun <reified T> countOfType(values: List<Any>): Int =\n\
             values.count { it is T }\n\
         fun use(values: List<Any>): Int = countOfType<String>(values)\n",
        "NestedReifiedLambda",
    );

    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::TypeOp {
            op: IrTypeOp::InstanceOf,
            type_operand: Ty::String,
            ..
        }
    )));
}

#[test]
fn same_file_inline_call_specializes_sized_array_allocation_type() {
    let ir = lower_single_source_with_jvm_stdlib(
        "inline fun <reified T> pair(first: T, second: T): Array<T> =\n\
             Array<T>(2) { if (it == 0) first else second }\n\
         fun use(): Array<String> = pair<String>(\"p\", \"q\")\n",
        "ReifiedSizedArray",
    );

    let body = ir
        .functions
        .iter()
        .find(|function| function.name == "use")
        .and_then(|function| function.body)
        .expect("ordinary caller body");
    let string_array = Ty::obj_args("kotlin/Array", &[Ty::String]);
    assert!(expression_subtree_contains(
        &ir,
        body,
        &|_, expression| matches!(
            expression,
            IrExpr::NewArray { array_type, .. } if *array_type == string_array
        )
    ));
    assert!(!expression_subtree_contains(
        &ir,
        body,
        &|_, expression| matches!(
            expression,
            IrExpr::NewArray { array_type, .. } if array_type.mentions_ty_param()
        )
    ));
}

#[test]
fn cross_source_inline_call_consumes_retained_fir_as_a_non_emitted_template() {
    let ir = lower_source_from_set(
        &[
            (
                "inline fun <reified T> checkedCast(value: Any): T = value as T",
                "Library",
            ),
            (
                "fun use(): String = checkedCast<String>(\"OK\")",
                "Consumer",
            ),
        ],
        1,
    );

    assert_eq!(ir.foreign_inline_templates.len(), 1);
    assert!(ir
        .foreign_inline_templates
        .iter()
        .all(|function| ir.inline_only_fns.contains(function)));
    assert!(ir.exprs.iter().any(|expression| matches!(
        expression,
        IrExpr::TypeOp {
            op: IrTypeOp::CastNonNull,
            type_operand: Ty::String,
            ..
        }
    )));
    assert!(ir.exprs.iter().all(|expression| !matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            ..
        } if matches!(&**call_callee, crate::ir::Callee::Module { name, .. } if name == "checkedCast"))));
}

#[test]
fn retained_inline_local_delegate_materializes_its_inline_convention_dependency() {
    let ir = lower_source_from_set(
        &[
            (
                "inline operator fun String.getValue(owner: Any?, property: Any): String = this\n\
                 inline fun <T, R> T.letValue(block: (T) -> R): R = block(this)\n\
                 object C {\n\
                 \x20   inline fun inlineFun() = {\n\
                 \x20       val value by \"OK\"\n\
                 \x20       value\n\
                 \x20   }.letValue { it() }\n\
                 }",
                "Library",
            ),
            ("fun use(): String = C.inlineFun()", "Consumer"),
        ],
        1,
    );

    let template_functions = ir
        .foreign_inline_templates
        .iter()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();
    assert_eq!(template_functions.len(), 3);
    let mut template_names = template_functions
        .iter()
        .map(|function| ir.functions[*function as usize].name.as_str())
        .collect::<Vec<_>>();
    template_names.sort_unstable();
    assert_eq!(template_names, ["getValue", "inlineFun", "letValue"]);
    assert!(template_functions
        .iter()
        .all(|function| ir.functions[*function as usize].body.is_some()));

    let template_targets = ir
        .checked_callable_functions
        .iter()
        .filter_map(|(&target, function)| template_functions.contains(function).then_some(target))
        .collect::<crate::fx_hash::HashSet<_>>();
    assert_eq!(template_targets.len(), 3);
    assert!(ir.exprs.iter().all(|expression| !matches!(
        expression,
        IrExpr::Call {
            callee: call_callee,
            ..
        } if matches!(&**call_callee, Callee::Module { target, .. }
                | Callee::CrossFile {
                    module_target: Some(target),
                    ..
                } if template_targets.contains(target)))));
}

#[test]
fn nested_generic_inline_expansion_specializes_its_result_storage() {
    let ir = lower_source_from_set(
        &[
            (
                "inline fun <T, R> T.mapValue(f: (T) -> R): R = f(this)\n\
                 inline fun <T, R> T.forwardMap(f: (T) -> R): R = mapValue(f)",
                "Library",
            ),
            ("fun use(): Int = 1.forwardMap { it + 1 }", "Consumer"),
        ],
        1,
    );
    let body = ir
        .functions
        .iter()
        .find(|function| function.name == "use")
        .and_then(|function| function.body)
        .expect("consumer body");

    assert!(!expression_subtree_contains(&ir, body, &|expression, _| {
        ir.inline_regions.contains(&expression) && ir.physical_type(expression).is_some()
    }));
    assert!(!expression_subtree_contains(&ir, body, &|_, expression| {
        let IrExpr::Variable {
            ty,
            init: Some(initial),
            named: false,
            ..
        } = expression
        else {
            return false;
        };
        ty.canonical_semantic() == Ty::Int
            && matches!(ir.expr(*initial), IrExpr::Const(IrConst::Null))
    }));
}

#[test]
fn consuming_sink_attaches_member_body_through_stable_classifier_identity() {
    let ir = lower_single_source(
        "class Box { fun answer(): Int = 42 }\n\
         fun read(box: Box): Int = box.answer()\n",
        "MemberSink",
    );

    assert_eq!(ir.checked_classifier_classes.len(), 1);
    let class = &ir.classes[0];
    assert_eq!(class.methods.len(), 1);
    assert_eq!(ir.functions[class.methods[0] as usize].name, "answer");
    assert!(ir.functions[class.methods[0] as usize].body.is_some());
}

#[test]
fn consuming_sink_publishes_generic_declaration_shapes_without_syntax_lookup() {
    let ir = lower_single_source(
        "interface Left\n\
         interface Right\n\
         class Box<out T> where T : Left, T : Right\n\
         fun <T : Any> id(value: T): T = value\n",
        "Generics",
    );

    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Box"))
        .expect("generic source class");
    assert_eq!(class.type_params, ["T"]);
    let class_signature = ir.class_signature("Box").expect("class generic signature");
    assert_eq!(class_signature.type_params.len(), 1);
    assert_eq!(
        class_signature.type_params[0].variance,
        crate::types::TypeVariance::Out
    );
    assert_eq!(class_signature.type_params[0].bounds.len(), 2);
    assert!(class_signature.type_params[0]
        .bounds
        .iter()
        .all(|(_, is_interface)| *is_interface));

    let (function, _) = ir
        .functions
        .iter()
        .enumerate()
        .find(|(_, function)| function.name == "id")
        .expect("generic source function");
    let function_signature = ir
        .signatures
        .get(&(function as u32))
        .expect("function generic signature");
    assert_eq!(function_signature.type_params.len(), 1);
    assert_eq!(function_signature.type_params[0].name, "T");
    assert_eq!(function_signature.type_params[0].bounds.len(), 1);
    assert_eq!(
        function_signature.params,
        [Ty::ty_param(
            &function_signature.type_params[0].semantic_name,
            Ty::obj("kotlin/Any")
        )]
    );
    assert_eq!(
        function_signature.ret,
        function_signature.params.first().copied()
    );
}

#[test]
fn generic_value_class_underlying_uses_its_declared_type_parameter_identity() {
    let ir = lower_single_source(
        "// LANGUAGE: +GenericInlineClassParameter\n\
         inline class ICInt<T : Int>(val value: T)\n\
         inline class ICIcInt<T : ICInt<Int>>(val value: T)\n",
        "GenericValueClassUnderlying",
    );

    for name in ["ICInt", "ICIcInt"] {
        let class = ir
            .classes
            .iter()
            .find(|class| class.fq_name.matches(name))
            .expect("generic value class");
        let signature = ir
            .class_signature(name)
            .expect("generic value-class signature");
        let underlying = class
            .fields
            .first()
            .expect("value-class underlying field")
            .ty;
        let crate::types::TyKind::TyParam(semantic, _) = underlying.kind() else {
            panic!("generic value-class underlying is not its type parameter: {underlying:?}");
        };
        assert!(signature
            .type_params
            .iter()
            .any(|parameter| parameter.semantic_name == semantic));
    }
}

#[test]
fn consuming_sink_publishes_one_recursive_function_bound() {
    let ir = lower_single_source(
        "interface Bound<T>\nfun <T : Bound<T>> pick(value: T): T = value\n",
        "RecursiveBound",
    );

    let function = ir
        .package_functions
        .iter()
        .find(|function| function.name == "pick")
        .expect("package function declaration metadata");
    let parameter = function
        .type_params
        .first()
        .expect("recursive type parameter");
    assert_eq!(
        parameter.bounds,
        [Ty::obj_args(
            "Bound",
            &[Ty::ty_param(
                &parameter.semantic_name,
                Ty::obj_args(
                    "Bound",
                    &[Ty::ty_param(
                        &parameter.semantic_name,
                        Ty::nullable(Ty::obj("kotlin/Any")),
                    )],
                ),
            )],
        )],
    );
}

#[test]
fn enclosing_receiver_path_lowers_from_stable_classifier_edges() {
    let ir = lower_single_source(
        "class Outer {\n\
             val outer = \"O\"\n\
             inner class Inner1 {\n\
                 val inner = \"I\"\n\
                 inner class Inner2 {\n\
                     fun Outer.read(): String = this@Inner1.inner + this@Outer.outer\n\
                 }\n\
             }\n\
         }\n",
        "EnclosingReceiver",
    );
    let inner2 = crate::types::type_name("Outer$Inner1$Inner2");
    let inner1 = crate::types::type_name("Outer$Inner1");
    let outer = crate::types::type_name("Outer");

    assert!(ir.exprs.iter().any(|expression| {
        let IrExpr::EnclosingInstance {
            receiver,
            inner,
            outer: selected_outer,
        } = expression
        else {
            return false;
        };
        if *inner != inner1 || *selected_outer != outer {
            return false;
        }
        matches!(
            ir.expr(*receiver),
            IrExpr::EnclosingInstance {
                inner,
                outer,
                ..
            } if *inner == inner2 && *outer == inner1
        )
    }));
}

#[test]
fn named_call_passes_constants_and_vals_in_place_when_reordered() {
    let ir = lower_single_source(
        "fun one(): Int = 1\n\
         fun selected(left: Int, middle: Int, right: Int): Int = left\n\
         fun caller(fixed: Int): Int = selected(right = 2, middle = fixed, left = one())\n",
        "NamedConstants",
    );
    let selected = ir
        .functions
        .iter()
        .position(|function| function.name == "selected")
        .unwrap() as u32;
    let (statements, call) = ir
        .exprs
        .iter()
        .find_map(|expression| {
            let IrExpr::Block {
                stmts,
                value: Some(call),
            } = expression
            else {
                return None;
            };
            matches!(
                ir.expr(*call),
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if matches!(&**call_callee, crate::ir::Callee::Local { function: target, .. } if *target == selected))
            .then_some((stmts.clone(), *call))
        })
        .expect("named call normalization block");
    let [spill] = statements.as_slice() else {
        panic!("expected only the call operand to be stored: {statements:?}");
    };
    assert!(matches!(
        ir.expr(*spill),
        IrExpr::Variable { init: Some(initializer), .. }
            if matches!(ir.expr(*initializer), IrExpr::Call { .. })
    ));
    let IrExpr::Call { args, .. } = ir.expr(call) else {
        unreachable!()
    };
    let [left, middle, right] = args.as_slice() else {
        panic!("expected three arguments: {args:?}");
    };
    assert!(matches!(ir.expr(*left), IrExpr::GetValue(_)));
    assert!(matches!(ir.expr(*middle), IrExpr::GetValue(_)));
    assert!(matches!(ir.expr(*right), IrExpr::Const(IrConst::Int(2))));
}

#[test]
fn consuming_sink_keeps_primary_and_secondary_constructor_semantics() {
    let ir = lower_single_source(
        "fun chosen(): String = \"chosen\"\n\
         fun one(): Int = 1\n\
         class Built(val number: Int, val text: String = \"default\") {\n\
             constructor(flag: Boolean = true) : this(text = chosen(), number = one()) { flag }\n\
         }\n",
        "Built",
    );

    assert_eq!(ir.checked_constructor_bodies.len(), 2);
    let mut constructors = ir.checked_constructor_bodies.values().collect::<Vec<_>>();
    constructors.sort_by_key(|constructor| constructor.ordinal);
    let primary = constructors[0];
    assert_eq!(primary.ordinal, 0);
    assert_eq!(primary.parameters.len(), 2);
    assert!(primary.defaults[0].is_none());
    assert!(primary.defaults[1].is_some());
    let class = &ir.classes[primary.class as usize];
    assert_eq!(class.ctor_args.len(), 2);
    assert!(class.ctor_args[0].is_field);
    assert!(class.ctor_args[1].is_field);
    assert!(!class.ctor_args[0].has_default);
    assert!(class.ctor_args[1].has_default);
    assert_eq!(class.fields[0].default, None);
    assert_eq!(
        class.fields[1].default,
        Some(IrConst::String("default".into()))
    );
    let secondary = constructors[1];
    assert_eq!(secondary.ordinal, 1);
    assert_eq!(secondary.parameters, [("flag".to_owned(), Ty::Boolean)]);
    assert!(secondary.defaults[0].is_some());
    assert!(matches!(
        ir.expr(secondary.delegation.expect("selected this-delegation")),
        IrExpr::Block {
            stmts,
            value: Some(value),
        } if stmts.len() == 2
            && matches!(ir.expr(*value), IrExpr::Block { stmts, value: None } if stmts.is_empty())
    ));
    assert_eq!(class.secondary_ctors.len(), 1);
    assert_eq!(class.secondary_ctors[0].delegate_args.len(), 2);
    assert!(matches!(
        class.secondary_ctors[0].delegate,
        crate::ir::CtorDelegateTarget::This {
            target: crate::ir::IrConstructorTarget { ordinal: 0, .. },
            ..
        }
    ));
    assert!(secondary.body.is_some());
}

#[test]
fn secondary_constructor_merges_checked_vararg_chunks_and_keeps_metadata_shape() {
    let ir = lower_single_source(
        "open class Parent(vararg values: String)\n\
         class Child : Parent {\n\
             constructor(vararg values: String) : super(\"O\", *values, \"K\") {}\n\
         }\n",
        "SecondaryVararg",
    );
    let child = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Child"))
        .expect("Child common class");
    let [constructor] = child.secondary_ctors.as_slice() else {
        panic!(
            "one Child secondary constructor: {:?}",
            child.secondary_ctors
        )
    };
    assert_eq!(constructor.vararg_index, Some(0));
    let [argument] = constructor.delegate_args.as_slice() else {
        panic!("one packed super-constructor argument")
    };
    assert!(matches!(
        ir.expr(*argument),
        IrExpr::Vararg {
            elements,
            spreads,
            ..
        } if elements.len() == 3 && spreads == &[false, true, false]
    ));
}

#[test]
fn inner_secondary_constructor_carries_its_checked_enclosing_prefix() {
    let ir = lower_single_source(
        "open class Base()\n\
         class Outer {\n\
             inner class Inner : Base {\n\
                 val stored: Any\n\
                 constructor(stored: Any) { this.stored = stored }\n\
             }\n\
         }\n",
        "InnerSecondaryPrefix",
    );

    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name == crate::types::type_name("Outer$Inner"))
        .expect("inner class common IR");
    assert_eq!(class.constructor_prefix_count, 1);
    assert_eq!(class.secondary_ctors.len(), 1);
    let constructor = &class.secondary_ctors[0];
    assert_eq!(constructor.prefix_params, [Ty::obj("Outer")]);
    assert_eq!(constructor.params, [Ty::obj("kotlin/Any")]);
    let body = constructor.body.expect("secondary constructor body");
    let mut pending = vec![body];
    let mut seen = crate::fx_hash::HashSet::default();
    let mut stores_value_from_slot_two = false;
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::SetField { value, .. } = ir.expr(expression) {
            stores_value_from_slot_two |= matches!(ir.expr(*value), IrExpr::GetValue(2));
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    assert!(stores_value_from_slot_two);
}

#[test]
fn consuming_sink_keeps_property_initializer_and_accessor_bodies() {
    let ir = lower_single_source(
        "val answer: Int = 42\n\
         val computed: Int get() = answer\n\
         class Box { var value: Int = 1; get() = field; set(next) { field = next } }\n",
        "Properties",
    );

    assert_eq!(ir.checked_properties.len(), 3);
    let property = |name: &str| {
        ir.checked_properties
            .values()
            .find(|property| property.name == name)
            .unwrap_or_else(|| panic!("missing property {name}"))
    };
    assert!(property("answer").initializer.is_some());
    assert!(property("answer").getter.is_none());
    assert!(property("computed").initializer.is_none());
    assert!(property("computed").getter.is_some());
    assert!(property("value").initializer.is_some());
    assert!(property("value").getter.is_some());
    assert!(property("value").setter.is_some());
    assert!(property("value").class.is_some());
    assert!(matches!(
        ir.expr(property("value").getter.expect("getter body")),
        IrExpr::GetField { .. }
    ));
}

#[test]
fn consuming_sink_keeps_class_initializers_and_enum_entry_construction() {
    let class_ir = lower_single_source(
        "class Box { val value: Int = 1; init { value } }\n",
        "Initializers",
    );
    assert_eq!(class_ir.checked_class_initializers.len(), 1);
    let initializer = &class_ir.checked_class_initializers[0];
    assert!(matches!(
        class_ir.expr(initializer.body),
        IrExpr::Block { .. }
    ));

    let enum_ir = lower_single_source("enum class Choice { FIRST, SECOND }\n", "Choices");
    assert_eq!(enum_ir.checked_enum_entry_bodies.len(), 2);
    let mut names = enum_ir
        .checked_enum_entry_bodies
        .values()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["FIRST", "SECOND"]);
    assert!(enum_ir
        .checked_enum_entry_bodies
        .values()
        .all(|entry| { matches!(enum_ir.expr(entry.construction), IrExpr::New { .. }) }));
}

#[test]
fn enum_entries_keep_the_selected_secondary_constructor_parameters() {
    let ir = lower_single_source(
        "enum class Choice {\n\
             TEXT(\"OK\"), EMPTY;\n\
             constructor(value: String)\n\
             constructor()\n\
         }\n",
        "EnumSecondaryConstructor",
    );
    let class = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Choice"))
        .expect("enum class common IR");
    assert_eq!(class.enum_entries.len(), 2);
    assert_eq!(
        class.enum_entries[0].constructor_parameter_types,
        [Ty::obj("kotlin/String")]
    );
    assert_eq!(class.enum_entries[0].constructor.ordinal, 1);
    assert!(class.enum_entries[1].constructor_parameter_types.is_empty());
    assert_eq!(class.enum_entries[1].constructor.ordinal, 2);
}

#[test]
fn consuming_sink_keeps_sealed_subclasses_from_the_stable_header() {
    let ir = lower_single_source(
        "sealed class Root\n\
         class Direct : Root()\n\
         class Container { class Nested : Root() }\n",
        "Sealed",
    );
    let root = ir
        .classes
        .iter()
        .find(|class| class.fq_name.matches("Root"))
        .expect("sealed root class");
    let mut subclasses = root.sealed_subclasses.iter_rendered().collect::<Vec<_>>();
    subclasses.sort_unstable();
    assert_eq!(subclasses, ["Container$Nested", "Direct"]);
}

#[test]
fn consuming_sink_materializes_source_iterator_protocol() {
    let ir = lower_single_source(
        "class WordsIterator {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): String = \"word\"\n\
         }\n\
         class Words { operator fun iterator(): WordsIterator = WordsIterator() }\n\
         fun run(words: Words) { for (word in words) { word } }\n",
        "Iterator",
    );
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::While { .. })));
    assert!(!ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(_))));
}

#[test]
fn consuming_sink_materializes_context_iterator_operands() {
    let ir = lower_single_source(
        "// LANGUAGE: +ContextReceivers\n\
         class Context\n\
         class Values\n\
         class ValuesIterator {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): Int = 1\n\
         }\n\
         context(Context)\n\
         operator fun Values.iterator(): ValuesIterator = ValuesIterator()\n\
         context(Context)\n\
         fun run() { for (value in Values()) { value } }\n",
        "ContextIterator",
    );
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::While { .. })));
    assert!(!ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(_))));
}

#[test]
fn consuming_sink_retains_member_function_context_arity() {
    let ir = lower_single_source(
        "// LANGUAGE: +ContextReceivers\n\
         class Foo {\n\
             context(Int)\n\
             fun four(dummy: Any?): Int = this@Int\n\
         }\n",
        "MemberContextFunction",
    );
    let function = ir
        .functions
        .iter()
        .enumerate()
        .find_map(|(id, function)| (function.name == "four").then_some(id as u32))
        .expect("member context function");

    assert_eq!(ir.declared_parameters(function).context_count, 1);
}

#[test]
fn consuming_sink_records_context_tailrec_it_cannot_loop() {
    let ir = lower_single_source(
        "// LANGUAGE: +ContextReceivers\n\
         context(Int)\n\
         tailrec fun down(n: Int): Int = if (n == 0) 0 else down(n - 1)\n\
         tailrec fun ordinary(n: Int): Int = if (n == 0) 0 else ordinary(n - 1)\n",
        "ContextTailrec",
    );
    let function = |name: &str| {
        ir.functions
            .iter()
            .enumerate()
            .find_map(|(id, function)| (function.name == name).then_some(id as u32))
            .unwrap_or_else(|| panic!("missing lowered function {name}"))
    };

    assert_eq!(
        ir.unlooped_tailrec.iter().copied().collect::<Vec<_>>(),
        vec![function("down")]
    );
    assert!(!ir.unlooped_tailrec.contains(&function("ordinary")));
}

#[test]
fn consuming_sink_lowers_member_extension_iterator_protocol() {
    let ir = lower_single_source(
        "class It { operator fun hasNext(): Boolean = false }\n\
         class C { operator fun iterator(): It = It() }\n\
         class X {\n\
             operator fun It.next(): Int = 5\n\
             fun run() { for (value in C()) { value } }\n\
         }\n",
        "MemberExtensionIterator",
    );
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::While { .. })));
    assert!(!ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Checked(_))));
}

#[test]
fn classifier_realization_keeps_companion_identity_without_name_inference() {
    let ir = lower_single_source(
        "class Box { companion object Named { val answer: Int = 42 } }\n",
        "Companion",
    );
    let companion = ir
        .classes
        .iter()
        .find(|class| class.is_companion)
        .expect("semantic companion class");
    let outer = ir
        .classes
        .iter()
        .find(|class| class.companion_class == Some(companion.fq_name))
        .expect("outer-to-companion declaration edge");
    assert_eq!(outer.fq_name.segment_ref(), "Box");
    assert_eq!(companion.fq_name.nested_segment_ref(), "Named");
    let answer = ir
        .checked_properties
        .values()
        .find(|property| property.name == "answer")
        .expect("companion property");
    assert_eq!(
        answer.class,
        Some(
            ir.classes
                .iter()
                .position(|class| class.is_companion)
                .unwrap() as u32
        )
    );
    assert!(answer
        .flags
        .has(crate::fir::DeclarationFlags::HAS_INITIALIZER));
}

#[test]
fn constructor_delegation_remains_distinct_from_object_construction() {
    let declaration = DeclarationId::from_raw(5);
    let constructor = CallableId::from_raw(6);
    let mut index = ResolvedModuleIndex::default();
    index
        .publish_signature(declaration, [Ty::Int], Ty::Unit)
        .unwrap();
    index.publish_constructor(constructor, declaration);

    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(5));
    let argument = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(9)),
    });
    let delegation = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::ConstructorDelegation(FirConstructorCall {
            target: FirConstructorTarget::Module {
                declaration: constructor,
                annotation: None,
            },
            context_parameter_count: 0,
            outer_parameter: None,
            outer_receiver: None,
            external_capture_arguments: None,
            parameter_types: Box::new([resolved(Ty::Int)]),
            arguments: Box::new([FirCallArgument::Expression {
                parameter: 0,
                value: argument,
                conversion: None,
            }]),
            substitutions: Box::new([]),
        }),
    });
    body.push_root(delegation);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &index, &mut ir).unwrap();
    assert!(matches!(
        ir.expr(lowered.roots[0]),
        IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::ConstructorDelegation {
            target: crate::ir::IrCheckedConstructorTarget::Module(target),
            arguments,
            ..
        } if *target == constructor && matches!(arguments.as_slice(), [IrCheckedArgument::Expression { parameter: 0, value: 0, .. }]))));
}

#[test]
fn block_bodied_local_function_keeps_its_explicit_return() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(8));
    let callable = body.allocate_local_callable();
    let mut nested = FirBody::new_local(body.owner(), callable);
    nested.set_debug_name("explicit");
    nested.set_result_type(resolved(Ty::Int));
    let value = nested.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(3)),
    });
    let returned = nested.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Nothing),
        kind: FirExprKind::Jump {
            kind: FirJumpKind::Return { target_depth: 0 },
            target: crate::fir::ControlTargetId::from_raw(0),
            value: Some(value),
        },
    });
    let nested_root = nested.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(returned),
    });
    nested.push_root(nested_root);
    let declaration = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::LocalFunction {
            declaration: crate::fir::BodyLocalCallableDeclarationId::new(body.owner(), 0),
            callable,
            suspend: false,
            operator: false,
            tailrec: false,
            body: Box::new(nested),
        },
    });
    body.push_root(declaration);

    let mut ir = IrFile::default();
    lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    let IrExpr::Block { stmts, value } = ir.expr(ir.functions[0].body.unwrap()) else {
        panic!("lifted body must be a block")
    };
    assert!(value.is_none());
    assert!(
        matches!(stmts.as_slice(), [root] if matches!(ir.expr(*root), IrExpr::Return(Some(_))))
    );
}

#[test]
fn default_expressions_are_lowered_but_not_inserted_into_body_roots() {
    let origin = OriginId::from_raw(0);
    let mut body = FirBody::new(BodyOwnerId::from_raw(10));
    let default = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Int),
        kind: FirExprKind::Constant(FirConstant::Int(12)),
    });
    body.add_default_value(crate::fir::FirDefaultValue {
        origin,
        parameter: 1,
        ty: resolved(Ty::Int),
        value: default,
    });

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    assert!(lowered.roots.is_empty());
    assert_eq!(lowered.defaults.as_ref(), &[(1, 0)]);
    assert!(matches!(ir.expr(0), IrExpr::Const(IrConst::Int(12))));
}

#[test]
fn unit_widening_materializes_a_value_after_the_source_effect() {
    let origin = OriginId::from_raw(0);
    let target = resolved(Ty::nullable(Ty::obj("kotlin/Any")));
    let mut body = FirBody::new(BodyOwnerId::from_raw(10));
    let effect = body.add_expr(FirExpr {
        origin,
        ty: resolved(Ty::Unit),
        kind: FirExprKind::Block {
            statements: Box::new([]),
            result: None,
        },
    });
    let widened = body.add_expr(FirExpr {
        origin,
        ty: target,
        kind: FirExprKind::ImplicitConversion {
            value: effect,
            conversion: FirConversion {
                origin,
                kind: FirConversionKind::NullabilityWidening { to: target },
            },
        },
    });
    let root = body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::Expression(widened),
    });
    body.push_root(root);

    let mut ir = IrFile::default();
    let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir).unwrap();
    let IrExpr::Block {
        stmts,
        value: Some(value),
    } = ir.expr(lowered.roots[0])
    else {
        panic!("Unit widening must run the source effect and then yield a value")
    };
    assert_eq!(stmts.len(), 1);
    assert!(matches!(ir.expr(*value), IrExpr::UnitInstance));
}

#[test]
fn common_ir_sink_consumes_scheduled_function_body_and_defaults() {
    let source = "fun sum(value: Int = 1): Int = value + 2";
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &[crate::source::SourceInput::kotlin(source).with_file_stem("Sink")],
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.take().expect("Pass 1 must finalize");
    let ordinary =
        streamed.ordinary_body_work(&analysis.files[0], crate::fir::SourceFileId::from_raw(0));
    let (index, mut inline_bodies, mut default_arguments, mut sources) =
        streamed.module.into_parts();
    let mut ir = IrFile::default();
    let mut sink =
        super::CommonIrBodySink::new(&index, crate::fir::SourceFileId::from_raw(0), &mut ir)
            .unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    for work in ordinary {
        let mut indexed_sink = sink.indexed(&index);
        crate::fir::check_and_dispatch_body(
            crate::fir::BodyCheckUnit {
                file: &analysis.files[0],
                info: analysis.types[0].as_ref().expect("checked type info"),
                source: crate::fir::SourceFileId::from_raw(0),
                index: &index,
            },
            work,
            sources.origins_mut(),
            &mut inline_bodies,
            &mut indexed_sink,
        )
        .unwrap();
    }
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    sink.finish(&index, |_| false).unwrap();

    assert_eq!(ir.functions.len(), 1);
    assert_eq!(ir.functions[0].name, "sum");
    assert_eq!(ir.functions[0].params, vec![Ty::Int]);
    assert_eq!(
        ir.facts(0)
            .params
            .as_ref()
            .and_then(|info| info.defaults.as_ref()),
        Some(&vec![Some(0)])
    );
    assert!(ir.functions[0].body.is_some());
}

#[test]
fn common_ir_sink_prepares_inline_bodies_before_ordinary_callers() {
    let source = "inline fun twice(value: Int): Int = value * 2\nfun answer(): Int = twice(21)";
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &[crate::source::SourceInput::kotlin(source).with_file_stem("InlineSink")],
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.take().expect("Pass 1 must finalize");
    let ordinary =
        streamed.ordinary_body_work(&analysis.files[0], crate::fir::SourceFileId::from_raw(0));
    let (index, inline_bodies, mut default_arguments, mut sources) = streamed.module.into_parts();
    assert_eq!(inline_bodies.len(), 1);
    let mut ir = IrFile::default();
    let mut sink =
        super::CommonIrBodySink::new(&index, crate::fir::SourceFileId::from_raw(0), &mut ir)
            .unwrap();
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    assert_eq!(inline_bodies.len(), 1);
    assert_eq!(sink.attached_body_count(), 1);

    let mut no_inline_insertions = crate::fir::InlineBodyStore::default();
    for work in ordinary {
        let mut indexed_sink = sink.indexed(&index);
        crate::fir::check_and_dispatch_body(
            crate::fir::BodyCheckUnit {
                file: &analysis.files[0],
                info: analysis.types[0].as_ref().expect("checked type info"),
                source: crate::fir::SourceFileId::from_raw(0),
                index: &index,
            },
            work,
            sources.origins_mut(),
            &mut no_inline_insertions,
            &mut indexed_sink,
        )
        .unwrap();
    }
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    assert_eq!(sink.attached_body_count(), 2);
    sink.finish(&index, |_| false).unwrap();
    assert!(no_inline_insertions.is_empty());
}

#[test]
fn spliced_immediate_suspend_lambda_keeps_empty_line_and_skips_continuation() {
    let ir = lower_single_source(
        r#"
            suspend fun ping(): String = "OK"
            suspend fun empty(): String {
                suspend {}()
                return ping()
            }
            suspend fun withBody(): String = suspend {
                val a = ping()
                a
            }()
        "#,
        "SplicedImmediateSuspendLambda",
    );

    let lambdas: Vec<_> = ir.lambda_origins.keys().copied().collect();
    assert_eq!(lambdas.len(), 2, "two immediate suspend lambdas");
    for lambda_fn in lambdas {
        assert!(ir.inline_only_fns.contains(&lambda_fn));
        assert!(ir.functions[lambda_fn as usize].body.is_none());
        assert!(!ir.lifted_functions.contains_key(&lambda_fn));
    }
    assert!(
        ir.exprs
            .iter()
            .all(|expr| !matches!(expr, IrExpr::CurrentContinuation)),
        "direct immediate suspend splice must not bind CurrentContinuation"
    );

    let ping_id = ir
        .functions
        .iter()
        .position(|function| function.name == "ping")
        .expect("ping function") as u32;
    let mut direct_blocks: Vec<_> = ir
        .fir_origins
        .iter()
        .filter_map(|(&expr, origin)| {
            matches!(
                origin,
                crate::ir::IrNodeOrigin::Synthetic {
                    kind: crate::fir::SyntheticOriginKind::DirectInvokeBlock,
                    ..
                }
            )
            .then_some(expr)
        })
        .collect();
    direct_blocks.sort_unstable();
    assert_eq!(
        direct_blocks.len(),
        2,
        "both immediate suspend lambdas must lower to DirectInvokeBlock"
    );
    assert!(
        ir.source_line(direct_blocks[0]).is_some(),
        "empty DirectInvokeBlock should preserve its source line"
    );
    assert!(
        ir.source_line(direct_blocks[1]).is_none(),
        "non-empty DirectInvokeBlock clears its own source line"
    );
    assert!(
        !ir.suspend_calls.is_empty()
            && ir.suspend_calls.keys().all(|&call| {
                matches!(
                    ir.expr(call),
                    IrExpr::Call { callee, .. }
                        if matches!(&**callee, Callee::Local { function: id, .. } if *id == ping_id)
                )
            }),
        "outer InvokeFunction must be removed from suspend_calls while inner ping() stays"
    );
}

pub(super) fn resolved(ty: Ty) -> ResolvedTy {
    ResolvedTy::new(ty).unwrap()
}
