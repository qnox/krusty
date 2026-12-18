// A receiver declared as a supertype (`Collection<T>.plus`) is still a constraint on `T` when the
// caller's receiver is a subtype carrying a caller type variable (`List<E>`). Before, the
// structural-only receiver match left `T` open, the collection argument alone fixed it to
// `List<E>`, and `plus(element: T)` then out-ranked `plus(elements: Iterable<T>)`.

class Box<out T>(val head: T, val tail: List<T>) : Iterable<T> {
override fun iterator(): Iterator<T> = (listOf(head) + tail).iterator()
}
fun <T> Box<T>.append(other: Box<T>): Box<T> = Box(head, tail + other)
fun <E> both(a: List<E>, b: List<E>): List<E> = a + b
fun <E> withSet(a: List<E>, b: Set<E>): List<E> = a + b
fun <E> withElement(a: List<E>, x: E): List<E> = a + x
fun <E> setPlus(a: Set<E>, b: List<E>): Set<E> = a + b
fun box(): String {
val appended = Box(1, listOf(2)).append(Box(3, listOf())).toList()
if (appended != listOf(1, 2, 3)) return "append: $appended"
if (both(listOf(1), listOf(2, 3)) != listOf(1, 2, 3)) return "both"
if (withSet(listOf("a"), setOf("b")) != listOf("a", "b")) return "withSet"
if (withElement(listOf(1), 2) != listOf(1, 2)) return "withElement"
if (setPlus(setOf(1), listOf(1, 2)) != setOf(1, 2)) return "setPlus"
return "OK"
}
