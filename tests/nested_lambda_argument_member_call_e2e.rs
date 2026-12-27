//! A lambda written inside an argument call of a member call is shaped by the member's parameter,
//! not judged before it is known: `put(mk("a") { it.clear() })` reports nothing, and a lambda
//! body that is wrong still reports exactly what kotlinc reports.

use super::common;

#[test]
fn a_lambda_inside_an_argument_call_is_typed_by_the_member_parameter() {
    common::assert_classes_identical_to_kotlinc(
        "lambdaThroughInfixArgumentOfMemberCall",
        include_str!("box_regressions/lambdaThroughInfixArgumentOfMemberCall.kt"),
        &["Box", "LambdaThroughInfixArgumentOfMemberCallKt"],
    );
}

#[test]
fn a_wrong_lambda_body_inside_an_argument_call_matches_kotlinc_diagnostics() {
    let source = r#"
class Box<E> { fun put(p: E) {} }
fun <A, B> mk(a: A, b: B): Pair<A, B> = Pair(a, b)
fun f(b: Box<Pair<String, (MutableList<Int>) -> Unit>>) {
    b.put(mk("a") { it.missing() })
    b.put(mk("a") { zzz })
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
