//! An expected type outside a return-only type parameter's bound still infers the call, as the
//! intersection of the two.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/ExpectedTypeOutsideTheBound.kt");
const STEM: &str = "ExpectedTypeOutsideTheBound";

#[test]
fn an_expected_type_outside_the_bound_infers_an_intersection() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    common::assert_classes_identical_to_kotlinc(
        STEM,
        PROGRAM,
        &["ExpectedTypeOutsideTheBoundKt", "Owner"],
    );
}

/// An invariant or `in` occurrence fixes the variable, or bounds it from below, so a bound the
/// expected argument is not under contradicts it.
#[test]
fn an_expected_argument_that_contradicts_the_bound_is_not_inferred() {
    let source = "\
interface Low
interface Other
interface View<V>
fun <V : CharSequence> make(): View<V> = TODO()
fun <V : Low> low(): View<V> = TODO()
fun <V : Low> nested(): View<View<V>> = TODO()
val invariant: View<Int> = make()
val below: View<in Other> = low()
val inside: View<out View<Other>> = nested()
val deeper: View<View<out Other>> = nested()
fun local() {
    val value: View<Int> = make()
}
";
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

/// The intersection the expected type makes of a reified parameter is not a type an inline body
/// can reify.
#[test]
fn a_reified_parameter_inferred_to_an_intersection_is_an_error() {
    let source = "\
open class Foo
interface Bar
inline fun <reified T : Foo> g(): T? = null
inline fun <R> f(block: () -> R?): R? = block()
val property: Bar? = g()
fun local() {
    val value: Bar? = g()
    f<Int> { g() }
}
";
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
