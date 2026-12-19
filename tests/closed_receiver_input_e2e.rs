//! Calls on a receiver whose type argument is projected away must report the same diagnostics as
//! kotlinc, including the nested positions where the projection is only visible as a captured type.

use super::common;

#[test]
fn closed_receiver_input_function_variance_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A>
fun <T> Bucket<T>.consume(action: (T) -> Unit) {}
fun <T> Bucket<T>.produce(action: () -> T) {}
fun allowed(value: Bucket<out Number>) = value.consume { _: Number -> }
fun closed(value: Bucket<out Number>) = value.produce { 7 }
fun star(value: Bucket<*>) = value.produce { 7 }
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn closed_receiver_input_mixed_projection_diagnostics_match_kotlinc() {
    let source = r#"
interface Bucket<A, B>
fun <A, B> Bucket<A, B>.first(value: A) {}
fun <A, B> Bucket<A, B>.second(value: B) {}
fun <A, B> Bucket<A, B>.both(value: Pair<A, B>) {}
fun mixed(value: Bucket<out Number, *>, argument: Pair<Nothing, Number>) {
    value.first(7)
    value.second(7)
    value.both(argument)
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
