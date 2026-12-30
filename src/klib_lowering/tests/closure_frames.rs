//! Serialized lexical captures and invocation parameters keep distinct value frames.

use super::demo_package::{demo, eqeq, not, Body, T};
use super::{base, local_symbol, public_symbol, validated};
use crate::ir::{IrExpr, IrParameterRole};
use crate::klib_lowering::DependencyBodyUnit;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrBody, KlibIrBranch, KlibIrExprId, KlibIrExprKind, KlibIrFunction, KlibIrParameter,
    KlibIrStatement, KlibIrType, KlibIrTypeArgument, KlibIrVariance,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSymbolKind};
use crate::types::Ty;

fn closure(
    body: &mut Body,
    rich: Option<usize>,
    first_read: Option<KlibIrExprId>,
    foreign: bool,
    form: Option<&str>,
) -> KlibIrExprId {
    closure_declaring(body, rich, first_read, foreign, form, T::Int)
}

/// [`closure`] whose first parameter is declared `first`, where its function type says `Int`.
fn closure_declaring(
    body: &mut Body,
    rich: Option<usize>,
    first_read: Option<KlibIrExprId>,
    foreign: bool,
    form: Option<&str>,
    first: T,
) -> KlibIrExprId {
    let symbol = local_symbol(KlibIrSymbolKind::Function, 90000);
    let int = body.ty(T::Int);
    let first = body.ty(first);
    let params = (0..2)
        .map(|ordinal| KlibIrParameter {
            base: base(local_symbol(
                KlibIrSymbolKind::ValueParameter,
                90001 + ordinal,
            )),
            // Deliberately shadows the enclosing parameter's spelling.
            name: "a".to_owned(),
            ty: if ordinal == 0 { first } else { int },
            vararg_element_type: None,
            default_value: None,
        })
        .collect::<Vec<_>>();
    let captured_int = first_read.unwrap_or_else(|| body.param(0));
    let captured_string = body.param(1);
    let own_first = body.get(&params[0].base.symbol, T::Int);
    let own_second = body.get(
        &if foreign {
            local_symbol(KlibIrSymbolKind::Variable, 99999)
        } else {
            params[1].base.symbol.clone()
        },
        T::Int,
    );
    let returned = body.expr(
        T::Nothing,
        KlibIrExprKind::Return {
            target: symbol.clone(),
            value: own_second,
        },
    );
    let function = body.arena.push_function(KlibIrFunction {
        base: base(symbol),
        name: "anonymous".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: params,
        return_type: int,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(vec![
            KlibIrStatement::Expression(captured_int),
            KlibIrStatement::Expression(captured_string),
            KlibIrStatement::Expression(own_first),
            KlibIrStatement::Expression(returned),
        ])),
    });
    let mut function_type = T::Any.klib();
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = &mut function_type
    else {
        unreachable!()
    };
    *classifier = public_symbol(
        KlibIrSymbolKind::Class,
        KlibPublicIdSignature::classifier(crate::types::type_name("kotlin/Function2")),
    );
    *arguments = vec![
        KlibIrTypeArgument::Type {
            variance: KlibIrVariance::Invariant,
            ty: int
        };
        3
    ];
    let ty = body.arena.push_type(function_type);
    let kind = if let Some(arity) = rich {
        let owner = format!("Function{arity}");
        let overridden = super::demo_package::operator(
            &["kotlin"],
            Some(&owner),
            "invoke",
            &vec![T::NullableAny.kotlin(); arity],
        );
        KlibIrExprKind::RichFunctionReference {
            bound_values: Vec::new(),
            reflection_target: None,
            overridden: public_symbol(KlibIrSymbolKind::Function, overridden.0),
            invoke: function,
            flags: 0,
            origin: form.map(str::to_owned),
        }
    } else {
        KlibIrExprKind::FunctionExpression {
            function,
            origin: form.map(str::to_owned),
        }
    };
    body.arena.push_expr(Some(ty), kind)
}

#[test]
fn serialized_closure_frames_separate_captures_from_own_parameters() {
    use crate::ir::IrCapturingCallable::{AnonymousFunction, Lambda};
    for (rich, form, capturer) in [
        (None, "LAMBDA", Lambda),
        (Some(2), "LAMBDA", Lambda),
        (None, "ANONYMOUS_FUNCTION", AnonymousFunction),
        (Some(2), "ANONYMOUS_FUNCTION", AnonymousFunction),
    ] {
        let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
            let lambda = closure(body, rich, None, false, Some(form));
            let answer = body.int(0);
            Some(vec![KlibIrStatement::Expression(lambda), body.ret(answer)])
        });
        let mut unit = DependencyBodyUnit::default();
        fixture
            .lower(&mut unit, "a", &[])
            .expect("immutable closure lowers");
        validated(unit.ir());
        let ir = unit.ir();
        let lambdas = ir
            .exprs
            .iter()
            .filter_map(|expression| match expression {
                IrExpr::Lambda {
                    impl_fn,
                    arity,
                    captures,
                    ..
                } => Some((*impl_fn, *arity, captures)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let [(implementation, arity, captures)] = lambdas.as_slice() else {
            panic!("expected exactly one closure")
        };
        assert_eq!(*arity, 2);
        assert_eq!(ir.lambda_own_params_from[implementation], 2);
        assert_eq!(
            ir.method_visibility(*implementation),
            crate::types::Visibility::Private
        );
        assert_eq!(captures.len(), 2);
        assert_eq!(
            captures
                .iter()
                .map(|id| match ir.exprs[*id as usize] {
                    IrExpr::GetValue(slot) => slot,
                    _ => panic!("a capture reads its exact enclosing binding"),
                })
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(
            ir.functions[*implementation as usize].params,
            vec![Ty::Int, Ty::String, Ty::Int, Ty::Int]
        );
        let identities = &ir
            .facts(*implementation)
            .params
            .as_ref()
            .unwrap()
            .identities;
        for identity in &identities[..2] {
            let IrParameterRole::CapturedValue { capture, .. } = identity.role else {
                panic!("these captures are values")
            };
            assert_eq!(capture.capturer, capturer);
        }
        assert!(matches!(
            identities[0].role,
            IrParameterRole::CapturedValue { ordinal: 0, .. }
        ));
        assert!(matches!(
            identities[1].role,
            IrParameterRole::CapturedValue { ordinal: 1, .. }
        ));
        assert_eq!(identities[2].role, IrParameterRole::Value);
        assert_eq!(identities[3].role, IrParameterRole::Value);
        assert_eq!(
            crate::ir::read_values(ir, ir.functions[*implementation as usize].body.unwrap()),
            [0, 1, 2, 3].into_iter().collect()
        );
        assert_eq!(
            identities
                .iter()
                .map(|identity| identity.source_name.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("a"), Some("b"), Some("a"), Some("a")]
        );
    }
}

#[test]
fn emitted_closure_roots_keep_generic_shapes_and_exclude_unsupported_forms() {
    use crate::klib_lowering::emitted_closure_function;
    use crate::metadata::klib_ir::tree::KlibIrNullability;
    use crate::types::type_name;

    for rich in [None, Some(2)] {
        demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
            let id = closure(body, rich, None, false, Some("LAMBDA"));
            let expression = body.arena.expr(id).clone();
            let function = match expression.kind {
                KlibIrExprKind::FunctionExpression { function, .. }
                | KlibIrExprKind::RichFunctionReference {
                    invoke: function, ..
                } => function,
                _ => unreachable!(),
            };
            assert_eq!(
                emitted_closure_function(&body.arena, &expression),
                Some(function)
            );

            // The outer shape does not bind enclosing type arguments. A missing generic binding
            // is a later semantic-header question, not permission to omit this closure's edges.
            let generic = body.arena.push_type(KlibIrType::Simple {
                classifier: local_symbol(KlibIrSymbolKind::TypeParameter, 99000),
                nullability: KlibIrNullability::NotSpecified,
                arguments: vec![],
                annotations: vec![],
                abbreviation: None,
            });
            let mut generic_function = body.arena.ty(expression.ty.unwrap()).clone();
            if let KlibIrType::Simple { arguments, .. } = &mut generic_function {
                arguments[2] = KlibIrTypeArgument::Type {
                    variance: KlibIrVariance::Invariant,
                    ty: generic,
                };
            }
            let generic_type = body.arena.push_type(generic_function);
            let mut generic_expression = expression.clone();
            generic_expression.ty = Some(generic_type);
            assert_eq!(
                emitted_closure_function(&body.arena, &generic_expression),
                Some(function)
            );

            for name in [
                "demo/Comparator",
                "kotlin/reflect/KFunction2",
                "kotlin/coroutines/SuspendFunction2",
            ] {
                let mut ty = body.arena.ty(expression.ty.unwrap()).clone();
                if let KlibIrType::Simple { classifier, .. } = &mut ty {
                    *classifier = public_symbol(
                        KlibIrSymbolKind::Class,
                        KlibPublicIdSignature::classifier(type_name(name)),
                    );
                }
                let ty = body.arena.push_type(ty);
                let mut unsupported = expression.clone();
                unsupported.ty = Some(ty);
                assert_eq!(
                    emitted_closure_function(&body.arena, &unsupported),
                    None,
                    "{name}"
                );
            }
            let mut missing_origin = expression.clone();
            match &mut missing_origin.kind {
                KlibIrExprKind::FunctionExpression { origin, .. }
                | KlibIrExprKind::RichFunctionReference { origin, .. } => *origin = None,
                _ => unreachable!(),
            }
            assert_eq!(emitted_closure_function(&body.arena, &missing_origin), None);
            for (ordinal, suspended) in [false, true].into_iter().enumerate() {
                let mut declaration = body.arena.function(function).clone();
                // The probe is a different function. The module indexes each file-local identity
                // once, and this copy exists only so the expression can name an excluded form.
                declaration.base.symbol = local_symbol(
                    KlibIrSymbolKind::Function,
                    91_000 + u32::try_from(ordinal).expect("a probe ordinal fits"),
                );
                if suspended {
                    declaration.base.flags |= crate::metadata::function_flags::IS_SUSPEND;
                } else {
                    declaration.body = None;
                }
                let target = body.arena.push_function(declaration);
                let mut unsupported = expression.clone();
                match &mut unsupported.kind {
                    KlibIrExprKind::FunctionExpression { function, .. }
                    | KlibIrExprKind::RichFunctionReference {
                        invoke: function, ..
                    } => *function = target,
                    _ => unreachable!(),
                }
                assert_eq!(emitted_closure_function(&body.arena, &unsupported), None);
            }
            if rich.is_some() {
                for mode in 0..3 {
                    let mut unsupported = expression.clone();
                    if let KlibIrExprKind::RichFunctionReference {
                        bound_values,
                        reflection_target,
                        flags,
                        ..
                    } = &mut unsupported.kind
                    {
                        match mode {
                            0 => bound_values.push(id),
                            1 => {
                                *reflection_target = Some(public_symbol(
                                    KlibIrSymbolKind::Function,
                                    KlibPublicIdSignature::classifier(type_name("demo/reflect")),
                                ))
                            }
                            _ => *flags = 1,
                        }
                    }
                    assert_eq!(emitted_closure_function(&body.arena, &unsupported), None);
                }
            }
            let answer = body.int(0);
            Some(vec![body.ret(answer)])
        });
    }
}

/// A captured `var` is declared as a shared cell, which the closure captures and reads its
/// element through, as checked FIR lowers a source closure capturing a `var`.
#[test]
fn a_mutable_serialized_capture_is_a_shared_cell() {
    let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
        let initial = body.int(7);
        let (declaration, symbol) = body.var(T::Int, initial);
        let read = body.get(&symbol, T::Int);
        let lambda = closure(body, Some(2), Some(read), false, Some("LAMBDA"));
        let answer = body.int(0);
        Some(vec![
            declaration,
            KlibIrStatement::Expression(lambda),
            body.ret(answer),
        ])
    });
    let mut unit = DependencyBodyUnit::default();
    fixture
        .lower(&mut unit, "a", &[])
        .expect("a captured var lowers into a shared cell");
    validated(unit.ir());
    let ir = unit.ir();
    let lambdas = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Lambda { impl_fn, .. } => Some(*impl_fn),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [implementation] = lambdas.as_slice() else {
        panic!("one closure: {lambdas:?}")
    };
    assert_eq!(
        ir.shared_capture_parameters
            .iter()
            .map(|(&key, &element)| (key, element))
            .collect::<Vec<_>>(),
        vec![((*implementation, 0), Ty::Int)]
    );
    let cells = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::RefNew { elem, init } => Some((*elem, init.is_some())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(cells, vec![(Ty::Int, true)]);
    let reads = ir
        .exprs
        .iter()
        .filter(|expression| matches!(expression, IrExpr::RefGet { elem, .. } if *elem == Ty::Int))
        .count();
    assert_eq!(reads, 1);
}

#[test]
fn a_null_test_does_not_narrow_a_shared_cell_inside_its_closure() {
    let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
        let initial = body.boolean(true);
        let (declaration, symbol) = body.var(T::NullableBoolean, initial);
        let read = body.get(&symbol, T::NullableBoolean);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![read, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let assignment = body.set(&symbol, null);
        let read = body.get(&symbol, T::NullableBoolean);
        let negated = body.builtin(not(), vec![read], None);
        let branch = body.block(
            vec![assignment, KlibIrStatement::Expression(negated)],
            T::Boolean,
        );
        let otherwise = body.boolean(false);
        let guarded = body.when_("IF", vec![(condition, branch)], otherwise, T::Boolean);
        let lambda = closure(body, Some(2), Some(guarded), false, Some("LAMBDA"));
        let answer = body.int(0);
        Some(vec![
            declaration,
            KlibIrStatement::Expression(lambda),
            body.ret(answer),
        ])
    });
    assert_eq!(
        fixture.declined("a", &[]),
        "the KLIB body of `demo.a` (it converts a value implicitly)"
    );
}

/// `var v: Boolean? = true; <closure over v>; if (v != null) !v else false`, where the closure
/// reads `v` or, with `assigns`, stores `null` to it.
fn guarded_read_beside_a_closure_over_the_var(assigns: bool) -> super::demo_package::Demo {
    demo(&[("a", &[T::Int, T::String], T::Int)], move |_, body| {
        let initial = body.boolean(true);
        let (declaration, symbol) = body.var(T::NullableBoolean, initial);
        let inside = if assigns {
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let KlibIrStatement::Expression(store) = body.set(&symbol, null) else {
                unreachable!("an assignment is an expression statement")
            };
            store
        } else {
            body.get(&symbol, T::NullableBoolean)
        };
        let lambda = closure(body, Some(2), Some(inside), false, Some("LAMBDA"));
        let tested = body.get(&symbol, T::NullableBoolean);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![tested, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let read = body.get(&symbol, T::NullableBoolean);
        let negated = body.builtin(not(), vec![read], None);
        let otherwise = body.boolean(false);
        let guarded = body.when_("IF", vec![(condition, negated)], otherwise, T::Boolean);
        let discarded = body.coerced(guarded);
        let answer = body.int(0);
        Some(vec![
            declaration,
            KlibIrStatement::Expression(lambda),
            KlibIrStatement::Expression(discarded),
            body.ret(answer),
        ])
    })
}

/// kotlinc keeps the narrowing a null test gives a `var` that closures only read, and drops it
/// for one a closure assigns.
#[test]
fn a_null_test_narrows_a_var_only_its_closures_read() {
    let mut unit = DependencyBodyUnit::default();
    guarded_read_beside_a_closure_over_the_var(false)
        .lower(&mut unit, "a", &[])
        .expect("a closure that only reads the var leaves the narrowing");
    validated(unit.ir());
    assert_eq!(
        guarded_read_beside_a_closure_over_the_var(true).declined("a", &[]),
        "the KLIB body of `demo.a` (it converts a value implicitly)"
    );
}

/// `var v: Boolean? = true; if (v != null) { <closure reading !v> } else {}`, followed by a store
/// of `null` to `v` when `store_after` is set.
fn closure_reading_a_guarded_var(store_after: bool) -> super::demo_package::Demo {
    demo(&[("a", &[T::Int, T::String], T::Int)], move |_, body| {
        let initial = body.boolean(true);
        let (declaration, symbol) = body.var(T::NullableBoolean, initial);
        let tested = body.get(&symbol, T::NullableBoolean);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![tested, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let read = body.get(&symbol, T::NullableBoolean);
        let negated = body.builtin(not(), vec![read], None);
        let lambda = closure(body, Some(2), Some(negated), false, Some("LAMBDA"));
        let present = body.block(vec![KlibIrStatement::Expression(lambda)], T::Unit);
        let absent = body.block(Vec::new(), T::Unit);
        let guard = body.when_("IF", vec![(condition, present)], absent, T::Unit);
        let mut statements = vec![declaration, KlibIrStatement::Expression(guard)];
        if store_after {
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            statements.push(body.set(&symbol, null));
        }
        let answer = body.int(0);
        statements.push(body.ret(answer));
        Some(statements)
    })
}

/// A closure created where a null test holds keeps the narrowing of a `var` nothing assigns after
/// the closure exists, and loses it for one the frame assigns afterwards.
#[test]
fn a_closure_keeps_the_narrowing_of_a_var_assigned_only_before_it() {
    let mut unit = DependencyBodyUnit::default();
    closure_reading_a_guarded_var(false)
        .lower(&mut unit, "a", &[])
        .expect("no assignment follows the closure");
    validated(unit.ir());
    assert_eq!(
        closure_reading_a_guarded_var(true).declined("a", &[]),
        "the KLIB body of `demo.a` (it converts a value implicitly)"
    );
}

#[test]
fn a_foreign_read_rolls_back_an_already_declared_serialized_closure() {
    let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
        let lambda = closure(body, Some(2), None, true, Some("LAMBDA"));
        let answer = body.int(0);
        Some(vec![KlibIrStatement::Expression(lambda), body.ret(answer)])
    });
    let mut unit = DependencyBodyUnit::default();
    let decline = fixture
        .lower(&mut unit, "a", &[])
        .expect_err("foreign symbol cannot capture by spelling");
    assert_eq!(
        decline.reason(),
        &crate::klib_lowering::KlibBodyDeclineReason::ForeignValue
    );
    super::demo_package::assert_unit_is_empty(&unit);
    assert!(unit.ir().lambda_own_params_from.is_empty());
    assert!(unit.ir().method_visibilities.is_empty());
}

/// The closure is invoked with the function type's arguments, so a parameter declared with a
/// supertype of the type's (Compose's `$composer: Composer?` for `Composer`) is accepted, and one
/// declared with an unrelated type is not.
#[test]
fn a_closure_parameter_may_be_a_supertype_of_its_function_types() {
    let fixture = |first| {
        demo(&[("a", &[T::Int, T::String], T::Int)], move |_, body| {
            let lambda = closure_declaring(body, Some(2), None, false, Some("LAMBDA"), first);
            let answer = body.int(0);
            Some(vec![KlibIrStatement::Expression(lambda), body.ret(answer)])
        })
    };
    let mut unit = DependencyBodyUnit::default();
    fixture(T::NullableInt)
        .lower(&mut unit, "a", &[])
        .expect("a nullable parameter accepts the type's Int");
    validated(unit.ir());
    let mut unit = DependencyBodyUnit::default();
    let decline = fixture(T::String)
        .lower(&mut unit, "a", &[])
        .expect_err("a String parameter does not accept the type's Int");
    assert_eq!(
        decline.reason(),
        &crate::klib_lowering::KlibBodyDeclineReason::SignatureMismatch(
            "a closure's declaration disagrees with its function type".to_owned()
        )
    );
    super::demo_package::assert_unit_is_empty(&unit);
}

#[test]
fn a_rich_closure_authenticates_the_invocation_role_of_its_override() {
    let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
        let lambda = closure(body, Some(1), None, false, Some("LAMBDA"));
        let answer = body.int(0);
        Some(vec![KlibIrStatement::Expression(lambda), body.ret(answer)])
    });
    let mut unit = DependencyBodyUnit::default();
    let decline = fixture
        .lower(&mut unit, "a", &[])
        .expect_err("Function1 is not Function2.invoke");
    assert_eq!(
        decline.reason(),
        &crate::klib_lowering::KlibBodyDeclineReason::SignatureMismatch(
            "a rich closure does not override its function invocation".to_owned()
        )
    );
    super::demo_package::assert_unit_is_empty(&unit);
}

#[test]
fn an_unrecorded_closure_source_form_is_not_inferred_from_its_encoding() {
    let fixture = demo(&[("a", &[T::Int, T::String], T::Int)], |_, body| {
        let lambda = closure(body, Some(2), None, false, None);
        let answer = body.int(0);
        Some(vec![KlibIrStatement::Expression(lambda), body.ret(answer)])
    });
    let mut unit = DependencyBodyUnit::default();
    let decline = fixture
        .lower(&mut unit, "a", &[])
        .expect_err("source form was not serialized");
    assert_eq!(
        decline.reason(),
        &crate::klib_lowering::KlibBodyDeclineReason::UnsupportedOperation(
            "a closure without a serialized source form"
        )
    );
    super::demo_package::assert_unit_is_empty(&unit);
}

/// A `(String) -> String` lambda that returns its `String?` parameter, or a `var` copying it, as
/// its function type states the argument non-null.
fn widened_parameter_closure(
    body: &mut Body,
    declared: T,
    copy: Option<bool>,
) -> (KlibIrExprId, KlibIrStatement) {
    let symbol = local_symbol(KlibIrSymbolKind::Function, 91000);
    let string = body.ty(T::String);
    let parameter = KlibIrParameter {
        base: base(local_symbol(KlibIrSymbolKind::ValueParameter, 91001)),
        name: "p".to_owned(),
        ty: body.ty(declared),
        vararg_element_type: None,
        default_value: None,
    };
    let mut statements = Vec::new();
    let mut read_symbol = parameter.base.symbol.clone();
    if let Some(reassigned) = copy {
        let initial = body.get(&parameter.base.symbol, declared);
        let (declaration, copy_symbol) = body.var(declared, initial);
        statements.push(declaration);
        if reassigned {
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            statements.push(body.set(&copy_symbol, null));
        }
        read_symbol = copy_symbol;
    }
    let read = body.get(&read_symbol, declared);
    let returned = body.expr(
        T::Nothing,
        KlibIrExprKind::Return {
            target: symbol.clone(),
            value: read,
        },
    );
    statements.push(KlibIrStatement::Expression(returned));
    let function = body.arena.push_function(KlibIrFunction {
        base: base(symbol),
        name: "anonymous".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: vec![parameter],
        return_type: string,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(statements)),
    });
    let mut function_type = T::Any.klib();
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = &mut function_type
    else {
        unreachable!()
    };
    *classifier = public_symbol(
        KlibIrSymbolKind::Class,
        KlibPublicIdSignature::classifier(crate::types::type_name("kotlin/Function1")),
    );
    *arguments = vec![
        KlibIrTypeArgument::Type {
            variance: KlibIrVariance::Invariant,
            ty: string
        };
        2
    ];
    let ty = body.arena.push_type(function_type);
    let lambda = body.arena.push_expr(
        Some(ty),
        KlibIrExprKind::FunctionExpression {
            function,
            origin: Some("LAMBDA".to_owned()),
        },
    );
    let answer = body.int(0);
    (lambda, body.ret(answer))
}

fn widened_parameter_outcome(declared: T, copy: Option<bool>) -> Result<(), String> {
    let fixture = demo(&[("a", &[T::Int], T::Int)], |_, body| {
        let (lambda, answer) = widened_parameter_closure(body, declared, copy);
        Some(vec![KlibIrStatement::Expression(lambda), answer])
    });
    let mut unit = DependencyBodyUnit::default();
    fixture
        .lower(&mut unit, "a", &[])
        .map(|_| ())
        .map_err(|decline| decline.to_string())
}

#[test]
fn a_parameter_its_function_type_states_non_null_is_proven_non_null() {
    assert_eq!(widened_parameter_outcome(T::NullableString, None), Ok(()));
}

#[test]
fn a_var_copying_a_proven_parameter_is_proven_while_nothing_assigns_it() {
    assert_eq!(
        widened_parameter_outcome(T::NullableString, Some(false)),
        Ok(())
    );
    assert_eq!(
        widened_parameter_outcome(T::NullableString, Some(true)),
        Err("the KLIB body of `demo.a` (it converts a value implicitly)".to_owned())
    );
}

/// How the closure `{ a() }` over the nullable function parameter `a` is guarded.
#[derive(Clone, Copy)]
enum Guard {
    /// Not at all.
    Unguarded,
    /// By the branch of `if (a != null)`.
    Test,
    /// By the selector of the safe call `a?.<closure>`.
    SafeCall,
}

fn closure_invoking_a_nullable_parameter(guard: Guard) -> super::demo_package::Demo {
    demo(
        &[("f", &[T::NullableFunction0Int], T::NullableFunction0Int)],
        move |_, body| {
            let symbol = local_symbol(KlibIrSymbolKind::Function, 90000);
            let int = body.ty(T::Int);
            let function = body.param(0);
            let invoke =
                super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]);
            let invocation = body.call_signature(invoke.0, vec![function], None, T::Int);
            let returned = body.expr(
                T::Nothing,
                KlibIrExprKind::Return {
                    target: symbol.clone(),
                    value: invocation,
                },
            );
            let function = body.arena.push_function(KlibIrFunction {
                base: base(symbol),
                name: "anonymous".to_owned(),
                constructor: false,
                type_parameters: Vec::new(),
                dispatch_receiver: None,
                context_parameters: Vec::new(),
                extension_receiver: None,
                regular_parameters: Vec::new(),
                return_type: int,
                overridden: Vec::new(),
                companion_extension_class: None,
                prepared_inline_file: None,
                body: Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(
                    returned,
                )])),
            });
            let lambda = body.expr(
                T::Function0Int,
                KlibIrExprKind::FunctionExpression {
                    function,
                    origin: Some("LAMBDA".to_owned()),
                },
            );
            let null = |body: &mut Body| body.constant(T::NullableNothing, KlibIrConstant::Null);
            let result = match guard {
                Guard::Unguarded => lambda,
                Guard::Test => {
                    let checked = body.param(0);
                    let absent = null(body);
                    let equals = body.builtin(eqeq(), vec![checked, absent], Some("EQEQ"));
                    let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
                    let otherwise = null(body);
                    body.when_(
                        "IF",
                        vec![(condition, lambda)],
                        otherwise,
                        T::NullableFunction0Int,
                    )
                }
                Guard::SafeCall => {
                    let receiver = body.param(0);
                    let (temporary, symbol) = body.variable_with(
                        T::NullableFunction0Int,
                        Some(receiver),
                        0,
                        "IR_TEMPORARY_VARIABLE",
                    );
                    let read = body.get(&symbol, T::NullableFunction0Int);
                    let absent = null(body);
                    let condition = body.builtin(eqeq(), vec![read, absent], Some("EQEQ"));
                    let none = null(body);
                    let otherwise = body.boolean(true);
                    let conditional = body.expr(
                        T::NullableFunction0Int,
                        KlibIrExprKind::When {
                            branches: vec![
                                KlibIrBranch {
                                    condition,
                                    result: none,
                                },
                                KlibIrBranch {
                                    condition: otherwise,
                                    result: lambda,
                                },
                            ],
                            origin: None,
                        },
                    );
                    body.expr(
                        T::NullableFunction0Int,
                        KlibIrExprKind::Block {
                            statements: vec![temporary, KlibIrStatement::Expression(conditional)],
                            origin: Some("SAFE_CALL".to_owned()),
                        },
                    )
                }
            };
            Some(vec![body.ret(result)])
        },
    )
}

#[test]
fn a_closure_invokes_a_stable_nullable_function_the_enclosing_test_proved_non_null() {
    for guard in [Guard::Test, Guard::SafeCall] {
        let fixture = closure_invoking_a_nullable_parameter(guard);
        let mut unit = DependencyBodyUnit::default();
        fixture
            .lower(&mut unit, "f", &[])
            .expect("the closure runs under the proof of its enclosing code");
        validated(unit.ir());
    }
}

#[test]
fn a_closure_invokes_no_nullable_function_without_a_null_proof() {
    assert_eq!(
        closure_invoking_a_nullable_parameter(Guard::Unguarded).declined("f", &[]),
        "the KLIB body of `demo.f` (it uses an invocation of a nullable function value)"
    );
}

/// `f(x: Int)` returns a reference whose adapter is `fun Int.<adapter>(): Int` with `x` bound as
/// its extension receiver, or `fun <adapter>(a: Int): Int` with `x` bound as its first parameter.
fn bound_adapter_reference(receiver: bool) -> super::demo_package::Demo {
    demo(&[("f", &[T::Int], T::Function0Int)], move |_, body| {
        let symbol = local_symbol(KlibIrSymbolKind::Function, 90000);
        let int = body.ty(T::Int);
        let bound = |ordinal: u32| KlibIrParameter {
            base: base(local_symbol(
                KlibIrSymbolKind::ValueParameter,
                90001 + ordinal,
            )),
            name: "a".to_owned(),
            ty: int,
            vararg_element_type: None,
            default_value: None,
        };
        let parameter = bound(0);
        let read = body.get(&parameter.base.symbol, T::Int);
        let returned = body.expr(
            T::Nothing,
            KlibIrExprKind::Return {
                target: symbol.clone(),
                value: read,
            },
        );
        let mut adapter = base(symbol);
        adapter.origin = "ADAPTER_FOR_CALLABLE_REFERENCE".to_owned();
        let (extension_receiver, regular_parameters) = if receiver {
            (Some(parameter), Vec::new())
        } else {
            (None, vec![parameter])
        };
        let function = body.arena.push_function(KlibIrFunction {
            base: adapter,
            name: "adapter".to_owned(),
            constructor: false,
            type_parameters: Vec::new(),
            dispatch_receiver: None,
            context_parameters: Vec::new(),
            extension_receiver,
            regular_parameters,
            return_type: int,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
            body: Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(
                returned,
            )])),
        });
        let value = body.param(0);
        let reference = body.expr(
            T::Function0Int,
            KlibIrExprKind::RichFunctionReference {
                bound_values: vec![value],
                reflection_target: Some(public_symbol(
                    KlibIrSymbolKind::Function,
                    KlibPublicIdSignature::classifier(crate::types::type_name("demo/target")),
                )),
                overridden: public_symbol(
                    KlibIrSymbolKind::Function,
                    super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]).0,
                ),
                invoke: function,
                flags: 0,
                origin: None,
            },
        );
        Some(vec![body.ret(reference)])
    })
}

#[test]
fn a_bound_adapter_takes_its_bound_value_as_the_extension_receiver_it_declares() {
    for receiver in [true, false] {
        let fixture = bound_adapter_reference(receiver);
        let mut unit = DependencyBodyUnit::default();
        fixture
            .lower(&mut unit, "f", &[])
            .expect("the bound value fills the adapter's leading parameter");
        validated(unit.ir());
    }
}
