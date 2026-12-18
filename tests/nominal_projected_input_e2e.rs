//! Applied nominal members retain the declaration input that an out/star projection closes.

use super::common;

#[test]
fn scalar_and_expanded_vararg_inputs_report_every_projected_receiver_error() {
    let source = r#"class Bucket<A> {
    fun put(value: A) {}
    fun many(vararg values: A) {}
}
fun closed(value: Bucket<out Number>) {
    value.put(1)
    value.many(2, 3)
}
fun star(value: Bucket<*>) {
    value.put(4)
    value.many(5)
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn nested_generic_producers_can_infer_bottom_for_closed_inputs() {
    let source = r#"
class Bucket<A> {
    fun put(value: A) {}
    fun many(vararg values: A) {}
}
fun <X> make(): X = throw IllegalStateException("bottom")
fun box(): String {
    val projected: Bucket<out Number> = Bucket<Number>()
    val star: Bucket<*> = Bucket<Number>()
    var caught = 0
    try { projected.put(make()) } catch (exception: IllegalStateException) { caught++ }
    try { projected.many(make()) } catch (exception: IllegalStateException) { caught++ }
    try { star.put(make()) } catch (exception: IllegalStateException) { caught++ }
    try { star.many(make()) } catch (exception: IllegalStateException) { caught++ }
    return if (caught == 4) "OK" else "missing bottom"
}
"#;
    common::expect_box_same_as_kotlinc(source, "NominalProjectedInputBottom");
}
