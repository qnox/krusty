use super::common;

/// A type variable that occurs under `in` and `out` positions of the declared result is bounded by
/// the expected type there (`R <: T <: Any?` for `Fn<in R, out Any?>`), not equated with it. Two
/// different expected types in those positions are no conflict, and the variable is solved from
/// both bounds.
#[test]
fn a_variable_in_contravariant_and_covariant_result_positions_is_solved_from_both_bounds() {
    let source = r#"
interface Fn<in A, out B>
class Id<T> : Fn<T, T>
fun <T> identity(): Fn<T, T> = Id()

fun <R> openCaller(): Fn<R, Any?> = identity()
fun <R : CharSequence> boundedCaller(): Fn<R, CharSequence> = identity()

fun box(): String {
    val widened: Fn<String, Any?> = identity()
    val narrowed: Fn<String, CharSequence> = identity()
    val open = openCaller<String>()
    val bounded = boundedCaller<String>()
    return if (widened is Id<*> && narrowed is Id<*> && open is Id<*> && bounded is Id<*>) "OK" else "fail"
}
"#;
    common::expect_box_same_as_kotlinc(source, "variant_expected_result_both_bounds");
}

/// The same holds for function types, whose parameters are contravariant and result covariant.
#[test]
fn a_variable_in_function_parameter_and_result_is_solved_from_both_bounds() {
    let source = r#"
fun <T> identityFunction(): (T) -> T = { it }

fun <R> openCaller(): (R) -> Any? = identityFunction()

fun box(): String {
    val widened: (String) -> Any? = identityFunction()
    val open = openCaller<String>()
    return if (widened("O") == "O" && open("K") == "K") "OK" else "fail"
}
"#;
    common::expect_box_same_as_kotlinc(source, "variant_expected_result_function_type");
}
