//! A library inline call (`let`, `run`, `with`) whose lambda produces a value class is expanded in
//! place: the lambda's body becomes the call's value, typed by the call's result. That value must
//! keep the representation the call's type gives it. krusty boxed it as if it crossed a
//! `FunctionN.invoke`, so `fun f(s: String): Id = s.let { Id(it) }` returned the box from a method
//! declared to return the carrier, and `map[k]?.let { Id(it) }` cast that box to `String`.
//! A body spliced into a library's inline bytecode (`map`) is boxed after the lambda's locals end,
//! where kotlinc boxes the replaced `invoke` result, so the debug ranges match too.

use super::common;

const SRC: &str = include_str!("box_regressions/anInlinedLambdaValueClassResultRuns.kt");

#[test]
fn an_inlined_lambda_value_class_result_keeps_the_call_representation() {
    let classes = common::classes_against_kotlinc_module(&[(
        "InlineLambdaValueClass.kt",
        &common::portable_sources::for_jvm(SRC),
    )]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}

/// A lambda whose function type returns a supertype of the value class its body produces boxes the
/// value itself, as kotlinc's lambda method does, whether the inline function is in this module or
/// a library. krusty left the carrier where the supertype was expected (moshi's
/// `associateBy({ it.signature }, { Invokable.InvokableMethod(it) })`).
#[test]
fn an_inlined_lambda_boxes_a_value_class_upcast_by_its_function_type() {
    const UPCAST: &str = include_str!("box_regressions/anInlinedLambdaValueClassUpcastResult.kt");
    common::expect_box_ok_with_stdlib(
        &common::portable_sources::for_jvm(UPCAST),
        "InlineLambdaValueClassUpcast",
    );
    let classes = common::classes_against_kotlinc_module(&[(
        "InlineLambdaValueClassUpcast.kt",
        &common::portable_sources::for_jvm(UPCAST),
    )]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}
