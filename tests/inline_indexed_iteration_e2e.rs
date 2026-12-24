//! `forEachIndexed` over a list and over an array expands the library's own loop: the counter is
//! read and stepped by one `iload; iinc`, the lambda's index and element are bound as locals of
//! their own (element stored first), the counter keeps the library's debug name, the invocation
//! line is restated after the overflow check, and an array's receiver and element locals keep the
//! body's erased types.

use super::common;

const SOURCE: &str = "\
class Indexed {\n\
    fun list(items: List<String>) {\n\
        items.forEachIndexed { index, item -> println(\"$index$item\") }\n\
    }\n\
\n\
    fun array(items: Array<String>) {\n\
        items.forEachIndexed { index, item -> println(\"$index$item\") }\n\
    }\n\
\n\
    fun plainArray(items: Array<String>) {\n\
        items.forEach { item -> println(item) }\n\
    }\n\
}\n\
";

#[test]
fn an_indexed_iteration_matches_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Indexed.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
