// An interface of another file supplies members of a collection the standard library declares over
// its element type: a call through the library's interface reaches the body, which takes the
// element as itself.

// FILE: Numbers.kt
interface Numbers : Set<Int> {
    override val size: Int get() = 2
    override fun isEmpty(): Boolean = false
    override fun contains(element: Int): Boolean = element == 4 || element == 5
    override fun iterator(): Iterator<Int> = listOf(4, 5).iterator()
}

interface FurtherNumbers : Numbers

// FILE: main.kt
class Held : Numbers {
    override fun containsAll(elements: Collection<Int>): Boolean = false
}

class Further : FurtherNumbers {
    override fun containsAll(elements: Collection<Int>): Boolean = false
}

fun <E> holds(values: Collection<E>, value: E): Boolean = values.contains(value)

@Suppress("UNCHECKED_CAST")
fun holdsAnything(values: Collection<Int>, value: Any?): Boolean = (values as Collection<Any?>).contains(value)

fun box(): String {
    for (values in listOf<Set<Int>>(Held(), Further())) {
        val answers = "${holds(values, 4)} ${holds(values, 6)} ${holdsAnything(values, "4")} ${values.toList()}"
        if (answers != "true false false [4, 5]") return answers
    }
    return "OK"
}
