//! Inputs of a member whose receiver projection hides a type argument: kotlinc reports the
//! direct prohibition at a loose or star argument, and a mismatch between distinct captures for a
//! whole array spread into the `vararg`.

use super::common;

#[test]
fn closed_receiver_input_vararg_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.put(vararg values: T) {}
fun allowed(value: Bucket<out Number>) = value.put()
fun closed(value: Bucket<out Number>) = value.put(1, 2)
fun star(value: Bucket<*>) = value.put(3)
fun spread(value: Bucket<out Number>, values: Array<out Number>) = value.put(*values)
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

/// Only a member's own captured result stays captured as an argument: one that passed through a
/// generic call was solved, and reads through its projection.
#[test]
fn a_capture_solved_by_a_generic_call_is_approximated_like_kotlinc() {
    let source = r#"
abstract class Setting<T> {
    abstract val current: T
    fun isDefault(value: T): Boolean = value == current
    fun read(): T = current
    fun nullable(): T? = current
}
fun <X> same(x: X): X = x
fun <X : Any> present(x: X?): X = x!!
fun star(held: Setting<*>) {
    held.isDefault(same(held.read()))
}
fun projected(held: Setting<out Int>) = held.isDefault(present(held.nullable()))
fun declared(held: Setting<out Number>) {
    val text: String = same(held.read())
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
