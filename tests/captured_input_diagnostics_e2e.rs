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
