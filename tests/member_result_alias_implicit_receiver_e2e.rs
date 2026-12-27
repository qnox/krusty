use super::common;

const LIBRARY: &str = "package dep\n\
    class Pair4<S, T, A, B>(val first: A)\n\
    typealias Lens<S, A> = Pair4<S, S, A, A>\n\
    typealias Fixed = Pair4<String, String, String, String>\n\
    class Focus\n\
    abstract class Base {\n\
    \x20   protected fun <A> lens(value: A): Lens<Focus, A> = TODO()\n\
    \x20   fun fixed(): Fixed = TODO()\n\
    }\n";

/// A property inferred from a member of a dependency's class, called through the implicit
/// receiver, records the typealias the member's result was spelled through, as it does when the
/// receiver is written.
#[test]
fn an_implicit_receiver_member_call_keeps_its_result_alias() {
    let lib = common::compile_lib("member_result_alias_implicit", LIBRARY)
        .expect("krusty compiles the dependency");
    common::assert_classes_identical_to_kotlinc_against(
        "Use",
        "package app\n\
         import dep.*\n\
         object Schema : Base() {\n\
         \x20   val generic = lens(\"a\")\n\
         \x20   val closed = fixed()\n\
         }\n",
        &["app/Schema"],
        &[lib],
    );
}
