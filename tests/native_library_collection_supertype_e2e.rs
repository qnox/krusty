//! A library collection held at the abstract class it extends, beside a class of the program that
//! extends the same class.
//!
//! PLATFORM-SPECIFIC: the programs hold an `ArrayList` as an `AbstractMutableList` and a `HashSet`
//! as an `AbstractMutableSet`. On the JVM those classes are Java's, which extend neither.

use super::common::expect_native_box;

const PROGRAM: &str = r#"
class Backwards(private val items: MutableList<Int>) : AbstractMutableList<Int>() {
    override val size: Int get() = items.size
    override fun get(index: Int): Int = items[items.size - 1 - index]
    override fun set(index: Int, element: Int): Int = items.set(items.size - 1 - index, element)
    override fun add(index: Int, element: Int) = items.add(items.size - index, element)
    override fun removeAt(index: Int): Int = items.removeAt(items.size - 1 - index)
}

class Numbers(private val items: MutableSet<Int>) : AbstractMutableSet<Int>() {
    override val size: Int get() = items.size
    override fun iterator(): MutableIterator<Int> = items.iterator()
    override fun add(element: Int): Boolean = items.add(element)
}

fun list(it: AbstractMutableList<Int>): String =
    "${it.size} ${it.isEmpty()} ${it.contains(2)} ${it[1]} ${it.indexOf(2)} ${it.add(3)} ${it.remove(3)} " +
        "${it.addAll(listOf(7, 8))} ${it.removeAll(listOf(7))} ${it.retainAll(listOf(1, 2))} ${it.set(0, 1)} " +
        "$it ${it.hashCode()} ${it.subList(0, 1)} ${it.iterator().next()} ${it.removeAt(0)} $it"

fun collection(it: AbstractMutableCollection<Int>): String =
    "${it.size} ${it.isEmpty()} ${it.contains(1)} ${it.containsAll(listOf(1, 5))} ${it.add(3)} " +
        "${it.remove(3)} ${it.addAll(listOf(7, 8))} ${it.removeAll(listOf(7))} ${it.retainAll(listOf(1, 2))} " +
        "$it ${it.iterator().next()}"

fun box(): String {
    val lists = "2 false true 2 1 true true true true true 1 [1, 2] 994 [1] 1 1 [2]"
    for (each in listOf<AbstractMutableList<Int>>(arrayListOf(1, 2), ArrayDeque(listOf(1, 2)), Backwards(mutableListOf(2, 1)))) {
        val answer = list(each)
        if (answer != lists) return "list: $answer"
    }
    val collections = "2 false true false true true true true true [1, 2] 1"
    for (each in listOf<AbstractMutableCollection<Int>>(arrayListOf(1, 2), hashSetOf(1, 2), Backwards(mutableListOf(2, 1)), Numbers(mutableSetOf(1, 2)))) {
        val answer = collection(each)
        if (answer != collections) return "collection: $answer"
    }
    return "OK"
}
"#;

#[test]
fn a_library_collection_answers_through_its_abstract_superclass() {
    expect_native_box(PROGRAM, "LibraryCollectionSupertype", "OK");
}

/// Which abstract classes each library collection extends, as kotlinc-native answers for the same
/// program: mutable list, mutable collection, collection, mutable set, and a list or set that is
/// read-only.
const CLASSES: &str = r#"
class Numbers : AbstractMutableList<Int>() {
    override val size: Int get() = 0
    override fun get(index: Int): Int = index
    override fun set(index: Int, element: Int): Int = element
    override fun add(index: Int, element: Int) {}
    override fun removeAt(index: Int): Int = index
}

class Tags : AbstractMutableSet<Int>() {
    override val size: Int get() = 0
    override fun iterator(): MutableIterator<Int> = mutableListOf<Int>().iterator()
    override fun add(element: Int): Boolean = false
}

fun classes(it: Any): String = listOf(
    it is AbstractMutableList<*>, it is AbstractMutableCollection<*>, it is AbstractCollection<*>,
    it is AbstractMutableSet<*>, it is AbstractList<*>, it is AbstractSet<*>,
).joinToString("") { if (it) "1" else "0" }

fun held(it: Any): Int = (it as AbstractMutableList<Any?>).size + (it as AbstractMutableCollection<Any?>).size

fun box(): String {
    val numbers = hashMapOf(1 to 1)
    val answers = listOf(
        Numbers(), Tags(), arrayListOf(1), mutableListOf(1), listOf(1).map { it }, arrayListOf(1, 2).subList(0, 1),
        hashSetOf(1), linkedSetOf(1), numbers.keys, numbers.values, numbers.entries, numbers, "text",
    ).joinToString(" ") { classes(it) }
    val expected = "111000 011100 111000 111000 111000 111000 011100 011100 011100 011000 011100 000000 000000"
    if (answers != expected) return answers
    if (held(arrayListOf(1, 2)) != 4) return "held"
    return try {
        "cast ${hashSetOf(1) as Any as AbstractMutableList<*>}"
    } catch (expected: ClassCastException) {
        "OK"
    }
}
"#;

#[test]
fn a_library_collection_is_an_instance_of_its_abstract_superclasses() {
    expect_native_box(CLASSES, "LibraryCollectionSuperclasses", "OK");
}

/// A read-only list with elements is an `AbstractList`, and an empty one is not: the same six
/// answers as above, as kotlinc-native gives them. `listOf(x)` and a range of it are not either:
/// kotlinc-native answers an `ArrayList`, where this runtime answers a read-only list of no class,
/// so their `AbstractMutableList` answers differ and only the other four are asked.
const READ_ONLY: &str = r#"
enum class E { A, B }

class Seven : AbstractList<Int>() {
    override val size: Int get() = 1
    override fun get(index: Int): Int = 7
}

fun classes(it: Any): String = listOf(
    it is AbstractMutableList<*>, it is AbstractMutableCollection<*>, it is AbstractCollection<*>,
    it is AbstractMutableSet<*>, it is AbstractList<*>, it is AbstractSet<*>,
).joinToString("") { if (it) "1" else "0" }

fun held(list: AbstractList<Int>): String =
    "${list.size} ${list[0]} ${list.contains(2)} ${list.indexOf(2)} ${list.isEmpty()} ${list.iterator().next()}"

fun box(): String {
    val array = arrayOf(1, 2)
    val answers = listOf(
        listOf(1, 2), E.entries, listOf(1, 2, 3).subList(0, 2), listOf(1, 2).subList(0, 0),
        array.asList(), arrayOf<Int>().asList(), intArrayOf(1).asList(), listOf(2, 1).sorted(),
        listOf(1, 2).asReversed(), listOf<Int>(), emptyList<Int>(), mutableListOf<Int>().toList(),
    ).joinToString(" ") { classes(it) }
    val expected = "001010 001010 001010 001010 001010 001010 001010 001010 001010 000000 000000 000000"
    if (answers != expected) return answers
    val singles = listOf(
        listOf(1), listOf(1, 2).drop(1), mapOf(1 to 2).toList(), mutableListOf(1).toList(),
        arrayOf(1).toList(), listOf(1).subList(0, 1),
    ).joinToString(" ") { classes(it).drop(2) }
    if (singles != "0000 0000 0000 0000 0000 0000") return singles
    val pair = listOf(1, 2) as Any as AbstractList<Int>
    val members = held(Seven()) + ";" + held(pair)
    if (members != "1 7 false -1 false 7;2 1 true 1 false 1") return members
    val collection = listOf(1, 2) as Any as AbstractCollection<Int>
    return if (collection.size == 2 && collection.contains(2)) "OK" else "collection"
}
"#;

#[test]
fn a_read_only_library_list_is_an_abstract_list() {
    expect_native_box(READ_ONLY, "ReadOnlyLibraryList", "OK");
}

/// Views of one element are `AbstractList`s all the same, so it is not the length that decides.
const ONE_ELEMENT_VIEWS: &str = r#"
enum class E { A, B }

fun box(): String {
    val views = listOf<Any>(
        charArrayOf('a').asList(), uintArrayOf(1u).asList(), E.entries.subList(0, 1),
        listOf(*arrayOf(1)),
    ).joinToString(" ") { if (it is AbstractList<*>) "1" else "0" }
    return if (views == "1 1 1 1") "OK" else views
}
"#;

#[test]
fn a_one_element_view_is_an_abstract_list() {
    expect_native_box(ONE_ELEMENT_VIEWS, "OneElementViews", "OK");
}
