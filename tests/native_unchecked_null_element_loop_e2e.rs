//! A library loop over a `List<Int>` that an unchecked cast let hold `null` misses the element where
//! the number is asked for, after the elements before it were read.
//!
//! PLATFORM-SPECIFIC: a program kotlinc-native builds reads the number through the `null` and dies
//! of a segmentation fault (`Quirk::NullReceiverIsNotChecked` records that no receiver is checked
//! there), so this program cannot join the shared box inventory, whose programs must answer `OK`
//! on kotlinc-native. krusty Native answers as kotlinc does on the JVM.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const SOURCE: &str = r#"
var log = ""

fun traced(label: String, value: Int): Int {
    log += label
    return value
}

@Suppress("UNCHECKED_CAST")
fun <T> unchecked(list: List<Any?>): List<T> = list as List<T>

fun box(): String {
    val holes = unchecked<Int>(arrayListOf<Any?>(1, null))
    val raised = try {
        holes.map { traced("m", it) }
        "none"
    } catch (e: ClassCastException) {
        "cast"
    } catch (e: NullPointerException) {
        "null"
    }
    return if (raised == "null" && log == "m") "OK" else "fail holes $raised $log"
}
"#;

#[test]
fn a_missing_element_is_missed_where_the_number_is_asked_for() {
    assert_eq!(kotlinc_box_result(SOURCE), "OK");
    expect_box_ok_with_stdlib(SOURCE, "UncheckedNullElementLoop");
    expect_native_box(SOURCE, "UncheckedNullElementLoop", "OK");
}
