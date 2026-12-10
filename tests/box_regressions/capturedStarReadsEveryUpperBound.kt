// A star projection of a formal with several upper bounds captures all of them: reading the
// member through `Both<*>` is usable as each bound, not just the first.
class Both<T>(val value: T) where T : CharSequence, T : Comparable<T>

fun length(b: Both<*>): Int = b.value.length

fun compare(b: Both<*>): Boolean = b.value.compareTo(b.value) == 0

fun box(): String {
    val b: Both<*> = Both("abc")
    return if (length(b) == 3 && compare(b)) "OK" else "fail"
}
