//! A template part that is a generic call's result typed as a primitive (`Box<Int>.v`,
//! `MutableState<Int>.value`) reaches the concatenation as the erased `Object` the getter
//! returns, as kotlinc's does: no `Number` cast, no `intValue`, and the `(String,Object)` form.
use super::common;

const SOURCE: &str = "package store\n\
                      \n\
                      class Box<T>(val v: T)\n\
                      fun <T> id(t: T): T = t\n\
                      \n\
                      fun property(b: Box<Int>): String = \"p:${b.v}\"\n\
                      fun call(): String = \"c:${id(1)}\"\n\
                      fun plus(b: Box<Int>): String = \"a\" + b.v + \"b\"\n\
                      interface State<out T> { val value: T }\n\
                      interface MutableState<T> : State<T> { override var value: T }\n\
                      class Impl<T>(override var value: T) : MutableState<T>\n\
                      private val state: MutableState<Int> = Impl(0)\n\
                      fun state(): String = \"cached:${state.value}\"\n\
                      fun pair(p: Pair<Int, Int>): String = \"${p.first}\"\n\
                      fun list(l: List<Int>): String = \"${l[0]}:${l.first()}\"\n\
                      fun entry(m: Map<String, Long>): String = \"${m.getValue(\"k\")}\"\n\
                      fun lazyValue(l: Lazy<Int>): String = \"v:${l.value}\"\n\
                      fun entryValue(e: Map.Entry<String, Int>): String = \"v:${e.value}\"\n\
                      fun two(b: Box<Int>, c: Box<Long>): String = \"${b.v}/${c.v}\"\n";

fn assert_identical(class: &str, jvm_target: Option<&str>) {
    common::byte_diff_against_kotlinc_cp_target(
        "GenericPrimitiveConcatenation",
        SOURCE,
        class,
        &[common::stdlib_jar()],
        jvm_target,
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}

#[test]
fn generic_primitive_results_are_appended_as_primitives_like_kotlinc() {
    assert_identical("store/GenericPrimitiveConcatenationKt", None);
}

#[test]
fn generic_primitive_results_are_concatenated_erased_like_kotlinc() {
    assert_identical("store/GenericPrimitiveConcatenationKt", Some("11"));
}
