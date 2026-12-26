//! The type common lowering records for a `when` or `if`, as fir2ir types it, and the `when` origin
//! fir2ir gives only a source `when`. The type is its checked result
//! when it is exhaustive down an unbraced `else if` chain, `Unit` otherwise.

use super::tests::lower_single_source;
use crate::ir::IrExpr;
use crate::types::Ty;

/// The recorded type of every `when` in `function`'s file, innermost first.
fn when_types(function: &str) -> Vec<Option<Ty>> {
    let ir = lower_single_source(
        &format!("fun next(x: Int): Int = x + 1\n{function}\n"),
        "WhenResultTypes",
    );
    (0..ir.exprs.len() as u32)
        .filter(|expression| matches!(ir.expr(*expression), IrExpr::When { .. }))
        .map(|expression| ir.whens.exhaustive.get(&expression).copied())
        .collect()
}

#[test]
fn an_exhaustive_else_if_chain_keeps_its_checked_type() {
    assert_eq!(
        when_types("fun f(x: Int) { if (x > 2) next(x) else if (x > 1) next(x) else x }"),
        [None]
    );
}

#[test]
fn an_else_if_chain_without_a_final_else_is_unit() {
    assert_eq!(
        when_types("fun f(x: Int) { if (x > 2) next(x) else if (x > 1) next(x) }"),
        [Some(Ty::Unit)]
    );
}

#[test]
fn an_else_if_chain_flattens_into_one_if_when_while_braced_else_stays_nested() {
    let flat = lower_single_source(
        "fun f(x: Int): Int = if (x == 1) 10 else if (x == 2) 20 else 30\n",
        "FlatElseIf",
    );
    let flat_whens: Vec<_> = flat
        .exprs
        .iter()
        .filter_map(|expr| match expr {
            IrExpr::When { branches, origin } => Some((branches.len(), *origin)),
            _ => None,
        })
        .collect();
    assert_eq!(flat_whens, [(3, crate::ir::IrWhenOrigin::If)]);

    let braced = lower_single_source(
        "fun f(x: Int): Int = if (x == 1) 10 else { if (x == 2) 20 else 30 }\n",
        "BracedElseIf",
    );
    let braced_whens: Vec<_> = braced
        .exprs
        .iter()
        .filter_map(|expr| match expr {
            IrExpr::When { branches, origin } => Some((branches.len(), *origin)),
            _ => None,
        })
        .collect();
    assert_eq!(
        braced_whens,
        [
            (2, crate::ir::IrWhenOrigin::If),
            (2, crate::ir::IrWhenOrigin::If),
        ]
    );
}

#[test]
fn a_braced_else_is_not_an_else_if_chain() {
    assert_eq!(
        when_types("fun f(x: Int) { if (x > 2) next(x) else { if (x > 1) next(x) } }"),
        [Some(Ty::Unit), None]
    );
}

#[test]
fn a_when_ending_in_an_open_else_if_is_unit() {
    assert_eq!(
        when_types("fun f(x: Int) { when { x > 2 -> next(x); else -> if (x > 1) next(x) } }"),
        [Some(Ty::Unit), Some(Ty::Unit)]
    );
    assert_eq!(
        when_types("fun f(x: Int) { when { x > 2 -> next(x); else -> x } }"),
        [Some(Ty::Int)]
    );
}

#[test]
fn a_safe_call_records_its_checked_nullable_bottom_result() {
    assert_eq!(
        when_types(
            "class C { fun fail(): Nothing = null!! }\nfun f(value: C?): Nothing? = value?.fail()"
        ),
        [Some(Ty::nullable(Ty::Nothing))]
    );
}

/// Whether each `when` in `function`'s file is recorded as a source `when`, innermost first.
fn source_when_origins(function: &str) -> Vec<bool> {
    let ir = lower_single_source(&format!("{function}\n"), "WhenOrigins");
    (0..ir.exprs.len() as u32)
        .filter(|expression| matches!(ir.expr(*expression), IrExpr::When { .. }))
        .map(|expression| ir.whens.source_lines.contains_key(&expression))
        .collect()
}

#[test]
fn only_a_source_when_carries_the_when_origin() {
    assert_eq!(
        source_when_origins(
            "fun f(x: Int, b: Boolean): Int { if (b && x > 0) return 1\n return when (x) { 1 -> 2 else -> 3 } }"
        ),
        [false, false, true]
    );
}

/// The result every value `when` in `source` yields, innermost first, after proving none is
/// missing.
fn when_results(source: &str) -> Vec<Ty> {
    let ir = lower_single_source(source, "WhenResults");
    assert_eq!(ir.unrecorded_when_result(), None);
    (0..ir.exprs.len() as u32)
        .filter(|expression| matches!(ir.expr(*expression), IrExpr::When { .. }))
        .filter_map(|expression| ir.when_result_type(expression))
        .collect()
}

#[test]
fn a_value_if_yields_its_checked_type_not_a_join_of_its_branches() {
    assert_eq!(
        when_results(
            "open class Base\nclass A : Base()\nclass B : Base()\n\
             fun f(c: Boolean): Base = if (c) A() else B()\n"
        ),
        [Ty::obj("Base")]
    );
}

#[test]
fn every_value_when_lowering_builds_records_its_result() {
    assert_eq!(
        when_results(
            "fun f(a: String?, b: String) = a ?: b\n\
             fun g(a: Boolean, b: Boolean) = a && b\n\
             fun h(a: Any) = a as? String\n"
        ),
        [Ty::String, Ty::Boolean, Ty::nullable(Ty::String)]
    );
}

#[test]
fn exhaustive_unit_when_value_wrappers_record_provenance() {
    let exhaustive = lower_single_source(
        "enum class En { A, B }\n\
         fun f(e: En): Any = when (e) { En.A -> {}\n En.B -> {} }\n",
        "UnitWrapperExhaustive",
    );
    assert!(
        !exhaustive.whens.unit_value_wrappers.is_empty(),
        "exhaustive Unit `when` widened to value should record unit_value_wrappers"
    );

    let coerced = lower_single_source(
        "fun nonUnit(): Int = 1\n\
         fun f() { nonUnit() }\n\
         fun openWhen(x: Int) { if (x > 0) {} }\n",
        "UnitWrapperExcluded",
    );
    assert!(
        coerced.whens.unit_value_wrappers.is_empty(),
        "non-exhaustive `when` or non-Unit CoerceToUnit must not record unit_value_wrappers"
    );
}
