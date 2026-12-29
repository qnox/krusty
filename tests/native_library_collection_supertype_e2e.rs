//! A library collection held at the abstract class it extends, beside a class of the program that
//! extends the same class.
//!
//! PLATFORM-SPECIFIC: the program holds an `ArrayList` as an `AbstractMutableList` and a `HashSet`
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
