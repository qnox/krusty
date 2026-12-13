//! Safe-call temporaries, their null proofs and guarded selectors, against checked FIR lowering.

use super::super::DependencyBodyUnit;
use super::demo_package::{demo, eqeq, not, source_body_with_stdlib, Body, Demo, T};
use super::{lowered_body, public_symbol, validated};
use crate::metadata::klib_ir::tree::{
    KlibIrArguments, KlibIrBranch, KlibIrExprId, KlibIrExprKind, KlibIrMemberAccess,
    KlibIrStatement, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSymbolKind};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    None,
    SourceVariable,
    ConditionReadsParameter,
    NonNullAbsentResult,
    ExtraStatement,
    SelectorReadType,
}

/// kotlinc's `fun f(a: Boolean?): Boolean? = a?.not()`.
fn fixture(defect: Defect) -> Demo {
    demo(
        &[("f", &[T::NullableBoolean], T::NullableBoolean)],
        move |_, body| {
            let value = body.param(0);
            let origin = if defect == Defect::SourceVariable {
                "DEFINED"
            } else {
                "IR_TEMPORARY_VARIABLE"
            };
            let (temporary, symbol) =
                body.variable_with(T::NullableBoolean, Some(value), 0, origin);
            let read = if defect == Defect::ConditionReadsParameter {
                body.param(0)
            } else {
                body.get(&symbol, T::NullableBoolean)
            };
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let condition = body.expr(
                T::Boolean,
                KlibIrExprKind::Call {
                    access: KlibIrMemberAccess {
                        symbol: public_symbol(KlibIrSymbolKind::Function, eqeq().0),
                        arguments: KlibIrArguments::Flat(vec![Some(read), Some(null)]),
                        type_arguments: vec![],
                        origin: Some("EQEQ".to_owned()),
                    },
                    super_qualifier: None,
                },
            );
            let absent = if defect == Defect::NonNullAbsentResult {
                body.boolean(false)
            } else {
                body.constant(T::NullableNothing, KlibIrConstant::Null)
            };
            let receiver = if defect == Defect::SelectorReadType {
                body.get(&symbol, T::NullableString)
            } else {
                body.get(&symbol, T::NullableBoolean)
            };
            let receiver =
                body.type_operator(KlibIrTypeOperator::ImplicitCast, receiver, T::Boolean);
            let selector = body.builtin(not(), vec![receiver], None);
            let otherwise = body.boolean(true);
            let conditional = body.expr(
                T::NullableBoolean,
                KlibIrExprKind::When {
                    branches: vec![
                        KlibIrBranch {
                            condition,
                            result: absent,
                        },
                        KlibIrBranch {
                            condition: otherwise,
                            result: selector,
                        },
                    ],
                    origin: None,
                },
            );
            let mut statements = vec![temporary, KlibIrStatement::Expression(conditional)];
            if defect == Defect::ExtraStatement {
                let extra = body.param(0);
                statements.insert(1, KlibIrStatement::Expression(extra));
            }
            let block = body.expr(
                T::NullableBoolean,
                KlibIrExprKind::Block {
                    statements,
                    origin: Some("SAFE_CALL".to_owned()),
                },
            );
            Some(vec![body.ret(block)])
        },
    )
}

#[test]
fn a_safe_call_lowers_as_checked_fir_lowers_it() {
    let fixture = fixture(Defect::None);
    let mut unit = DependencyBodyUnit::default();
    let function = fixture.lower(&mut unit, "f", &[]).unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        source_body_with_stdlib(
            "fun f(a: Boolean?): Boolean? {\n return a?.not()\n}\n",
            "f",
            1
        )
    );
    assert_eq!(unit.ir().safe_calls.len(), 1);
}

#[test]
fn a_malformed_safe_call_declines_by_its_exact_boundary() {
    let mismatch = "its serialized declaration disagrees with the selected one: ";
    for (defect, reason) in [
        (
            Defect::SourceVariable,
            "a safe call does not declare a compiler temporary",
        ),
        (
            Defect::ConditionReadsParameter,
            "a safe-call null proof does not name its exact temporary",
        ),
        (
            Defect::NonNullAbsentResult,
            "a safe-call null proof does not name its exact temporary",
        ),
        (
            Defect::ExtraStatement,
            "a safe call does not contain one temporary and a conditional",
        ),
        (
            Defect::SelectorReadType,
            "a safe-call receiver read is typed apart from its temporary",
        ),
    ] {
        assert_eq!(
            fixture(defect).declined("f", &[]),
            format!("the KLIB body of `demo.f` ({mismatch}{reason})"),
            "{defect:?}"
        );
    }
}

fn null_test(body: &mut Body, read: KlibIrExprId) -> KlibIrExprId {
    let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
    body.builtin(eqeq(), vec![read, null], Some("EQEQ"))
}

#[test]
fn a_mutable_loop_guard_expires_after_a_write_before_the_read() {
    for in_condition in [false, true] {
        let demo = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
            let input = body.param(0);
            let (declaration, symbol) = body.var(T::NullableBoolean, input);
            let guarded = body.get(&symbol, T::NullableBoolean);
            let is_null = null_test(body, guarded);
            let is_not_null = body.builtin(not(), vec![is_null], None);
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let store = body.set(&symbol, null);
            let read = body.get(&symbol, T::NullableBoolean);
            let narrowed = body.builtin(not(), vec![read], None);
            let discarded = KlibIrStatement::Expression(body.coerced(narrowed));
            let (condition, statements) = if in_condition {
                let truth = KlibIrStatement::Expression(body.boolean(true));
                let rhs = body.block(vec![store, truth], T::Boolean);
                let falsity = body.boolean(false);
                (
                    body.when_("ANDAND", vec![(is_not_null, rhs)], falsity, T::Boolean),
                    vec![discarded],
                )
            } else {
                (is_not_null, vec![store, discarded])
            };
            let loop_body = body.block(statements, T::Unit);
            let loop_ = body.loop_(1, condition, loop_body, false);
            let result = body.boolean(false);
            Some(vec![declaration, loop_, body.ret(result)])
        });
        assert_eq!(
            demo.declined("f", &[]),
            "the KLIB body of `demo.f` (it converts a value implicitly)",
            "write in condition: {in_condition}"
        );
    }
}

#[test]
fn an_outer_mutable_guard_cannot_prove_reads_on_a_nested_back_edge() {
    let demo = demo(
        &[("f", &[T::NullableBoolean, T::Boolean], T::Boolean)],
        |_, body| {
            let input = body.param(0);
            let (declaration, symbol) = body.var(T::NullableBoolean, input);
            let guarded = body.get(&symbol, T::NullableBoolean);
            let is_null = null_test(body, guarded);
            let is_not_null = body.builtin(not(), vec![is_null], None);
            let read = body.get(&symbol, T::NullableBoolean);
            let narrowed = body.builtin(not(), vec![read], None);
            let discarded = KlibIrStatement::Expression(body.coerced(narrowed));
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let store = body.set(&symbol, null);
            let inner_body = body.block(vec![discarded, store], T::Unit);
            let repeat = body.param(1);
            let inner = body.loop_(2, repeat, inner_body, false);
            let outer_body = body.block(vec![inner], T::Unit);
            let outer = body.loop_(1, is_not_null, outer_body, false);
            let result = body.boolean(false);
            Some(vec![declaration, outer, body.ret(result)])
        },
    );
    assert_eq!(
        demo.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
}
