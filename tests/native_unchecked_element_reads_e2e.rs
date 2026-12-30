//! A number read out of a collection that an unchecked cast put another object into.
//!
//! The element type of a collection is erased, so `(numbers as MutableList<Any>).add("z")` stores a
//! `String` where the declared type promises an `Int`, and only the read can find it out. It raises
//! `ClassCastException`, as on the JVM and in kotlinc-native, for every type that is carried
//! unboxed and however the element is read.
//!
//! PLATFORM-SPECIFIC: kotlinc-wasm has no exception for such a read, and the module traps there, so
//! the program is not one of the regressions every backend shares.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const READS: &str = r#"
fun put(collection: Any, value: Any?) {
    (collection as MutableCollection<Any?>).add(value)
}

fun putEntry(map: Any, key: Any, value: Any) {
    (map as MutableMap<Any, Any>)[key] = value
}

fun refused(name: String, read: () -> Any?): String {
    try {
        return "$name read ${read()}; "
    } catch (expected: ClassCastException) {
        return ""
    }
}

fun <T> list(first: T, stored: Any): MutableList<T> = mutableListOf(first).also { put(it, stored) }

fun everyType(): String =
    refused("Byte") { val value: Byte = list<Byte>(1, "z")[1]; value } +
        refused("Short") { val value: Short = list<Short>(1, "z")[1]; value } +
        refused("Int") { val value: Int = list(1, "z")[1]; value } +
        refused("Long") { val value: Long = list(1L, "z")[1]; value } +
        refused("Char") { val value: Char = list('a', "z")[1]; value } +
        refused("Boolean") { val value: Boolean = list(true, "z")[1]; value } +
        refused("Float") { val value: Float = list(1f, "z")[1]; value } +
        refused("Double") { val value: Double = list(1.0, "z")[1]; value } +
        refused("UByte") { val value: UByte = list<UByte>(1u, "z")[1]; value } +
        refused("UShort") { val value: UShort = list<UShort>(1u, "z")[1]; value } +
        refused("UInt") { val value: UInt = list(1u, "z")[1]; value } +
        refused("ULong") { val value: ULong = list(1uL, "z")[1]; value } +
        refused("Int from Boolean") { val value: Int = list(1, true)[1]; value } +
        refused("Boolean from Int") { val value: Boolean = list(true, 1)[1]; value } +
        refused("Int from UInt") { val value: Int = list(1, 1u)[1]; value }

fun everyRead(): String {
    val numbers = list(1, "z")
    return refused("operand") { numbers[1] + 1 } +
        refused("loop") { var sum = 0; for (number in numbers) sum += number; sum } +
        refused("indices") { var sum = 0; for (index in numbers.indices) sum += numbers[index]; sum } +
        refused("iterator") { val each = numbers.iterator(); each.next(); val value: Int = each.next(); value } +
        refused("last") { val value: Int = numbers.last(); value } +
        refused("first") { val value: Int = numbers.asReversed().first(); value } +
        refused("destructuring") { val (_, value) = numbers; value + 1 } +
        refused("forEach") { var sum = 0; numbers.forEach { sum += it }; sum } +
        refused("sum") { numbers.sum() } +
        refused("subList") { val value: Int = numbers.subList(1, 2)[0]; value } +
        refused("read-only") { val list: List<Int> = numbers; val value: Int = list[1]; value } +
        refused("set") { val value: Int = list(1, "z").set(1, 5); value } +
        refused("removeAt") { val value: Int = list(1, "z").removeAt(1); value }
}

fun otherCollections(): String {
    val values = linkedMapOf(1 to 1)
    putEntry(values, 1, "z")
    val keys = linkedMapOf<Int, Int>()
    putEntry(keys, "z", 1)
    return refused("Set") { val set = linkedSetOf(1); put(set, "z"); var sum = 0; for (number in set) sum += number; sum } +
        refused("Map value") { val value: Int = values[1]!!; value } +
        refused("Map.values") { val value: Int = values.values.first(); value } +
        refused("Map key") { var sum = 0; for ((key, _) in keys) sum += key; sum } +
        refused("ArrayDeque") { val deque = ArrayDeque<Int>(); put(deque, "z"); val value: Int = deque.first(); value }
}

fun untouched(): String {
    val numbers = list(1, "z")
    val value: Int = numbers[0]
    val all: Collection<Any> = numbers
    return if (value == 1 && all.toString() == "[1, z]") "" else "$value $all"
}

fun box(): String = (everyType() + everyRead() + otherCollections() + untouched()).ifEmpty { "OK" }
"#;

#[test]
fn a_number_read_where_another_object_is_stored_is_refused() {
    expect_box_ok_with_stdlib(READS, "UncheckedElementReads");
    expect_native_box(READS, "UncheckedElementReads", "OK");
}
