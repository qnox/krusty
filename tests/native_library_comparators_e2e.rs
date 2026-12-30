//! A comparator the standard library makes from a selector, given an object the selector does not
//! take.
//!
//! `compareBy<String> { it.length }` is inlined with the comparator it makes. A caller holding it as
//! a `Comparator<Any>` passes any object, and the selector raises `ClassCastException`, as on the
//! JVM and in kotlinc-native.
//!
//! PLATFORM-SPECIFIC: kotlinc-wasm traps in the selector, so the program is not one of the
//! regressions every backend shares.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const COMPARATORS: &str = r#"
inline fun fails(action: () -> Any?): Boolean = try {
    action()
    false
} catch (e: ClassCastException) {
    true
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val numbers = listOf(1, 2) as List<String>
    val texts = listOf("abc", "a")
    val by = compareBy<String> { it.length }
    val byDescending = compareByDescending<String> { it.length }
    val then = compareBy<String> { 0 }.thenBy { it.length }
    for ((index, each) in listOf(by, byDescending, then).withIndex()) {
        if (!fails { (each as Comparator<Any>).compare(1, 2) }) return "comparator $index"
        val order = each.compare("abc", "a")
        if (order != (if (index == 1) -1 else 1)) return "comparator $index order $order"
    }
    if (!fails { numbers.sortedBy { it.length } }) return "sortedBy"
    if (texts.sortedBy { it.length } != listOf("a", "abc")) return "sortedBy order"
    if (!fails { numbers.sortedByDescending { it.length } }) return "sortedByDescending"
    if (!fails { numbers.sortedWith(compareBy({ it.length }, { it })) }) return "several selectors"
    if (!fails { (naturalOrder<String>() as Comparator<Any>).compare(1, "") }) return "naturalOrder"
    return "OK"
}
"#;

#[test]
fn a_library_comparator_refuses_an_object_its_selector_does_not_take() {
    expect_box_ok_with_stdlib(COMPARATORS, "LibraryComparators");
    expect_native_box(COMPARATORS, "LibraryComparators", "OK");
}
