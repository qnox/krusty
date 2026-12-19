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
    /// The selector reads its temporary with no `IMPLICIT_CAST`, as kotlinc serializes the smart
    /// cast of a temporary the null test proved non-null.
    BareSelectorRead,
    /// The selector reads the nullable parameter itself, not the temporary the null test proved.
    SelectorReadsParameter,
    /// The block's own type excludes null, though a safe call's result admits it.
    NonNullResultType,
}

/// kotlinc's `fun f(a: Boolean?): Boolean? = a?.not()`.
fn fixture(defect: Defect) -> Demo {
    fixture_with_snapshot(defect, T::NullableBoolean)
}

fn fixture_with_snapshot(defect: Defect, snapshot: T) -> Demo {
    demo(
        &[("f", &[T::NullableBoolean], T::NullableBoolean)],
        move |_, body| {
            let mut value = body.param(0);
            if snapshot == T::Boolean {
                value = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, snapshot);
            }
            let origin = if defect == Defect::SourceVariable {
                "DEFINED"
            } else {
                "IR_TEMPORARY_VARIABLE"
            };
            let (temporary, symbol) = body.variable_with(snapshot, Some(value), 0, origin);
            let read = if defect == Defect::ConditionReadsParameter {
                body.param(0)
            } else {
                body.get(&symbol, snapshot)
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
                body.get(&symbol, snapshot)
            };
            let receiver = match defect {
                Defect::BareSelectorRead => receiver,
                Defect::SelectorReadsParameter => body.param(0),
                _ if snapshot == T::Boolean => receiver,
                _ => body.type_operator(KlibIrTypeOperator::ImplicitCast, receiver, T::Boolean),
            };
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
            let block_type = if defect == Defect::NonNullResultType {
                T::Boolean
            } else {
                T::NullableBoolean
            };
            let block = body.expr(
                block_type,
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

/// A legacy producer can preserve the safe-call shape after smart-casting its receiver.
#[test]
fn a_non_null_safe_call_snapshot_executes_only_the_selector() {
    let candidate = fixture_with_snapshot(Defect::None, T::Boolean);
    let mut unit = DependencyBodyUnit::default();
    candidate.lower(&mut unit, "f", &[]).unwrap();
    validated(unit.ir());
    assert!(unit.ir().safe_calls.is_empty());
    assert!(unit.ir().null_guards.is_empty());
    assert_eq!(
        unit.ir()
            .exprs
            .iter()
            .filter(|expression| matches!(expression, crate::ir::IrExpr::Variable { .. }))
            .count(),
        1,
    );

    for defect in [Defect::ConditionReadsParameter, Defect::NonNullAbsentResult] {
        assert_eq!(
            fixture_with_snapshot(defect, T::Boolean).declined("f", &[]),
            "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: a safe-call null proof does not name its exact temporary)",
            "{defect:?}",
        );
    }
}

#[test]
fn a_safe_call_block_with_a_non_null_type_is_declined() {
    for snapshot in [T::NullableBoolean, T::Boolean] {
        assert_eq!(
            fixture_with_snapshot(Defect::NonNullResultType, snapshot).declined("f", &[]),
            "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: a safe call has a non-null result type)",
            "{snapshot:?}",
        );
    }
}

#[test]
fn a_selector_reading_its_proven_temporary_without_a_cast_lowers_as_the_cast_one_does() {
    let mut unit = DependencyBodyUnit::default();
    let bare = fixture(Defect::BareSelectorRead);
    let function = bare.lower(&mut unit, "f", &[]).unwrap();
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
    assert_eq!(
        fixture(Defect::SelectorReadsParameter).declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
}

/// `a != null`, as kotlinc serializes it: the negation of the `EQEQ` null comparison.
fn non_null_test(body: &mut Body) -> KlibIrExprId {
    let read = body.param(0);
    let equals = null_test(body, read);
    body.builtin(not(), vec![equals], Some("EXCLEQ"))
}

fn null_test(body: &mut Body, read: KlibIrExprId) -> KlibIrExprId {
    let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
    body.builtin(eqeq(), vec![read, null], Some("EQEQ"))
}

/// kotlinc serializes the smart cast of an immutable local or a parameter to the non-null type as
/// the bare read, but only where a null test of the value holds. Without one the read has no
/// proof, and a mutable value has none a later assignment cannot end.
#[test]
fn a_nullable_read_with_no_null_proof_does_not_pass_as_its_smart_cast() {
    let stable = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
        let read = body.param(0);
        let negated = body.builtin(not(), vec![read], None);
        Some(vec![body.ret(negated)])
    });
    assert_eq!(
        stable.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );

    let mutable = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
        let value = body.param(0);
        let (variable, symbol) = body.var(T::NullableBoolean, value);
        let read = body.get(&symbol, T::NullableBoolean);
        let condition = null_test(body, read);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let assignment = body.set(&symbol, null);
        let read = body.get(&symbol, T::NullableBoolean);
        let negated = body.builtin(not(), vec![read], None);
        let present = body.block(
            vec![assignment, KlibIrStatement::Expression(negated)],
            T::Boolean,
        );
        let absent = body.boolean(false);
        let otherwise = body.boolean(true);
        let guarded = body.expr(
            T::Boolean,
            KlibIrExprKind::When {
                branches: vec![
                    KlibIrBranch {
                        condition,
                        result: absent,
                    },
                    KlibIrBranch {
                        condition: otherwise,
                        result: present,
                    },
                ],
                origin: None,
            },
        );
        Some(vec![variable, body.ret(guarded)])
    });
    assert_eq!(
        mutable.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
}

#[test]
fn a_nullable_type_parameter_cannot_be_returned_as_non_null_without_evidence() {
    let unguarded = demo(&[("f", &[T::NullableP], T::Any)], |_, body| {
        let value = body.param(0);
        Some(vec![body.ret(value)])
    });
    assert_eq!(
        unguarded.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
}

#[test]
fn a_guarded_nullable_type_parameter_can_supply_a_non_null_operand() {
    let guarded = demo(&[("f", &[T::NullableP, T::Any], T::Any)], |_, body| {
        let value = body.param(0);
        let condition = null_test(body, value);
        let fallback = body.param(1);
        let leave = body.return_(fallback);
        let guard = body.expr(
            T::Unit,
            KlibIrExprKind::When {
                branches: vec![KlibIrBranch {
                    condition,
                    result: leave,
                }],
                origin: Some("IF".to_owned()),
            },
        );
        let value = body.param(0);
        Some(vec![KlibIrStatement::Expression(guard), body.ret(value)])
    });
    let mut unit = DependencyBodyUnit::default();
    let _ = guarded
        .lower(&mut unit, "f", &[])
        .expect("the guard proves the operand");
    validated(unit.ir());
}

#[test]
fn a_null_test_proves_a_stable_read_in_the_branch_it_guards() {
    let guarded = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
        let condition = non_null_test(body);
        let read = body.param(0);
        let negated = body.builtin(not(), vec![read], None);
        let otherwise = body.boolean(false);
        let guarded = body.when_("IF", vec![(condition, negated)], otherwise, T::Boolean);
        Some(vec![body.ret(guarded)])
    });
    let mut unit = DependencyBodyUnit::default();
    let function = guarded.lower(&mut unit, "f", &[]).unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        source_body_with_stdlib(
            "fun f(a: Boolean?): Boolean {\n return if (a != null) !a else false\n}\n",
            "f",
            1
        )
    );
}

#[test]
fn a_null_test_proves_the_right_operand_of_a_conjunction() {
    let conjunction = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
        let condition = non_null_test(body);
        let read = body.param(0);
        let negated = body.builtin(not(), vec![read], None);
        let otherwise = body.boolean(false);
        let both = body.when_("ANDAND", vec![(condition, negated)], otherwise, T::Boolean);
        Some(vec![body.ret(both)])
    });
    let mut unit = DependencyBodyUnit::default();
    let function = conjunction.lower(&mut unit, "f", &[]).unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        source_body_with_stdlib(
            "fun f(a: Boolean?): Boolean {\n return a != null && !a\n}\n",
            "f",
            1
        )
    );
}

/// The proof of `if (a == null) return false` holds for the rest of the block.
#[test]
fn a_null_test_that_leaves_the_block_proves_the_rest_of_it() {
    let early = demo(&[("f", &[T::NullableBoolean], T::Boolean)], |_, body| {
        let read = body.param(0);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let condition = body.builtin(eqeq(), vec![read, null], Some("EQEQ"));
        let absent = body.boolean(false);
        let leave = body.return_(absent);
        let exit = body.expr(
            T::Unit,
            KlibIrExprKind::When {
                branches: vec![KlibIrBranch {
                    condition,
                    result: leave,
                }],
                origin: Some("IF".to_owned()),
            },
        );
        let read = body.param(0);
        let negated = body.builtin(not(), vec![read], None);
        Some(vec![KlibIrStatement::Expression(exit), body.ret(negated)])
    });
    let mut unit = DependencyBodyUnit::default();
    let function = early.lower(&mut unit, "f", &[]).unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        source_body_with_stdlib(
            "fun f(a: Boolean?): Boolean {\n if (a == null) return false\n return !a\n}\n",
            "f",
            1
        )
    );
}

/// In `if (c) {} else if (a == null) return false` the path where `c` holds never tests `a`, so
/// the rest of the block has no proof: only the leading branches that leave prove their conditions.
#[test]
fn a_null_test_after_a_branch_that_falls_through_proves_nothing() {
    let late = demo(
        &[("f", &[T::NullableBoolean, T::Boolean], T::Boolean)],
        |_, body| {
            let first = body.param(1);
            let nothing = body.block(vec![], T::Unit);
            let read = body.param(0);
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let second = body.builtin(eqeq(), vec![read, null], Some("EQEQ"));
            let absent = body.boolean(false);
            let leave = body.return_(absent);
            let exit = body.expr(
                T::Unit,
                KlibIrExprKind::When {
                    branches: vec![
                        KlibIrBranch {
                            condition: first,
                            result: nothing,
                        },
                        KlibIrBranch {
                            condition: second,
                            result: leave,
                        },
                    ],
                    origin: Some("IF".to_owned()),
                },
            );
            let read = body.param(0);
            let negated = body.builtin(not(), vec![read], None);
            Some(vec![KlibIrStatement::Expression(exit), body.ret(negated)])
        },
    );
    assert_eq!(
        late.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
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
