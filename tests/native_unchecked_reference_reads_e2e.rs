//! An object read out of a collection that an unchecked cast put an object of another class into.
//!
//! The element type of a collection is erased, so only the read of a `MutableList<String>` can find
//! out that it holds something else. It raises `ClassCastException`, as on the JVM and in
//! kotlinc-native, wherever a library declaration answers its own type parameter, a library body
//! that is inlined included.
//!
//! PLATFORM-SPECIFIC: kotlinc-wasm has no exception for such a read, and the module traps there, so
//! the program is not one of the regressions every backend shares.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const READS: &str = r#"
open class Animal(val name: String)
class Dog(name: String) : Animal(name)
enum class Color { RED }
interface Named { val name: String }
class Tag(override val name: String) : Named

fun <T> list(first: T, stored: Any?): MutableList<T> {
    val list = mutableListOf(first)
    (list as MutableList<Any?>).add(stored)
    return list
}

fun refused(name: String, read: () -> Any?): String {
    try {
        return "$name read ${read()}; "
    } catch (expected: ClassCastException) {
        return ""
    }
}

fun everyClass(): String =
    refused("String") { val value: String = list("a", 5)[1]; value } +
        refused("String?") { val value: String? = list<String?>("a", 5)[1]; value } +
        refused("subclass") { val value: Dog = list(Dog("a"), Animal("b"))[1]; value.name } +
        refused("enum") { val value: Color = list(Color.RED, "RED")[1]; value } +
        refused("interface") { val value: Named = list<Named>(Tag("a"), "b")[1]; value.name } +
        refused("List") { val value: List<Int> = list(listOf(1), 5)[1]; value.size } +
        refused("CharSequence") { val value: CharSequence = list<CharSequence>("a", 5)[1]; value.length } +
        refused("IntArray") { val value: IntArray = list(intArrayOf(1), longArrayOf(1))[1]; value.size } +
        refused("Throwable") { val value: Exception = list(Exception(), Error())[1]; value.message }

fun length(text: String): Int = text.length

fun everyRead(): String {
    val texts = list("a", 5)
    return refused("receiver") { texts[1].length } +
        refused("argument") { length(texts[1]) } +
        refused("loop") { var sum = 0; for (text in texts) sum += text.length; sum } +
        refused("iterator") { val each = texts.iterator(); each.next(); val value: String = each.next(); value } +
        refused("last") { val value: String = texts.last(); value } +
        refused("destructuring") { val (_, value) = texts; length(value) } +
        refused("forEach") { var sum = 0; texts.forEach { sum += it.length }; sum } +
        refused("map") { texts.map { it.length } } +
        refused("fold") { texts.fold("") { all, text -> all + text } } +
        refused("set") { val value: String = list("a", 5).set(1, "b"); value } +
        refused("removeAt") { val value: String = list("a", 5).removeAt(1); value } +
        refused("Map value") { val value: String = values()["a"]!!; value } +
        refused("not null") { val value: String = texts[1]!!; value } +
        refused("throw") { throw list(Exception(), "z")[1] } +
        refused("function value") { val value: String = ({ 5 } as () -> String)(); value } +
        refused("Map.Entry") { val value: String = values().entries.first().value; value }
}

// The JVM knows the class of an array's elements and refuses the cast itself.
fun texts(): Array<String> = arrayOf<Any>("a", 5) as Array<String>

fun arrays(): String =
    refused("array") { texts()[1].length } +
        refused("array loop") { var sum = 0; for (text in texts()) sum += text.length; sum } +
        refused("array forEach") { var sum = 0; texts().forEach { sum += it.length }; sum }

fun values(): MutableMap<String, String> {
    val values = linkedMapOf("a" to "a")
    (values as MutableMap<String, Any>)["a"] = 5
    return values
}

fun untouched(): String {
    val animals = list<Animal?>(Animal("a"), null)
    animals.add(Dog("b"))
    val names = animals.map { it?.name }.toString()
    val texts = list("a", 5)
    texts[1]
    val all: Collection<Any> = texts
    val read = "$names $all ${all.last()} ${(all as List<Any>)[1]}"
    return if (read == "[a, null, b] [a, 5] 5 5") "" else read
}

fun box(): String = (everyClass() + everyRead() + arrays() + untouched()).ifEmpty { "OK" }
"#;

#[test]
fn an_object_of_another_class_than_the_one_read_is_refused() {
    expect_box_ok_with_stdlib(READS, "UncheckedReferenceReads");
    expect_native_box(READS, "UncheckedReferenceReads", "OK");
}

/// The same for a value class, which is read out of a box of its own class.
const VALUE_CLASS_READS: &str = r#"
@kotlin.jvm.JvmInline
value class Meters(val count: Int)

@kotlin.jvm.JvmInline
value class Feet(val count: Int)

@kotlin.jvm.JvmInline
value class Name(val text: String)

@kotlin.jvm.JvmInline
value class Holder<T>(val value: T)

fun <T> list(first: T, stored: Any?): MutableList<T> {
    val list = mutableListOf(first)
    (list as MutableList<Any?>).add(stored)
    return list
}

fun refused(name: String, read: () -> Any?): String {
    try {
        return "$name read ${read()}; "
    } catch (expected: ClassCastException) {
        return ""
    }
}

fun everyClass(): String =
    refused("Meters") { list(Meters(1), "z")[1].count } +
        refused("Meters from Feet") { list(Meters(1), Feet(1))[1].count } +
        refused("Meters from Int") { list(Meters(1), 1)[1].count } +
        refused("Name") { list(Name("a"), "z")[1].text } +
        refused("Holder") { list(Holder(1), "z")[1].value } +
        refused("Result") { list(Result.success(1), "z")[1].isSuccess } +
        refused("Meters?") { val value: Meters? = list<Meters?>(null, "z")[1]; value?.count } +
        refused("Name?") { val value: Name? = list<Name?>(null, "z")[1]; value?.text }

fun everyRead(): String {
    val lengths = list(Meters(1), "z")
    return refused("loop") { var sum = 0; for (length in lengths) sum += length.count; sum } +
        refused("last") { val value: Meters = lengths.last(); value.count } +
        refused("destructuring") { val (_, value) = lengths; value.count } +
        refused("forEach") { var sum = 0; lengths.forEach { sum += it.count }; sum } +
        refused("argument") { count(lengths[1]) }
}

fun count(length: Meters): Int = length.count

fun untouched(): String {
    val lengths = list<Meters?>(Meters(1), null)
    val read = "${lengths[0]?.count} ${lengths[1]?.count} ${list(Holder("a"), Holder("b"))[1].value}"
    return if (read == "1 null b") "" else read
}

fun box(): String = (everyClass() + everyRead() + untouched()).ifEmpty { "OK" }
"#;

#[test]
fn a_value_class_read_where_another_object_is_stored_is_refused() {
    expect_box_ok_with_stdlib(VALUE_CLASS_READS, "UncheckedValueClassReads");
    expect_native_box(VALUE_CLASS_READS, "UncheckedValueClassReads", "OK");
}
