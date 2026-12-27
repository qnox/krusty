use super::common;

/// A call written with its package (`dep.sub.run { }`) selects the same declaration as the
/// imported call, so the typealias its result was spelled through reaches the metadata of a
/// function whose result type is inferred from it.
#[test]
fn a_package_qualified_call_keeps_its_result_alias() {
    let lib = common::compile_lib(
        "qualified_call_result_alias",
        "package dep.sub\n\
         typealias Done = Unit\n\
         typealias Total<A> = Pair<A, A>\n\
         fun run(block: () -> Unit): Done = Unit\n\
         fun <A> total(value: A): Total<A> = Pair(value, value)\n",
    )
    .expect("krusty compiles the dependency");
    common::assert_classes_identical_to_kotlinc_against(
        "Use",
        "package app\n\
         class Holder {\n\
         \x20   fun done() = dep.sub.run { }\n\
         \x20   fun total() = dep.sub.total(\"a\")\n\
         \x20   val property = dep.sub.run { }\n\
         }\n",
        &["app/Holder"],
        &[lib],
    );
}
