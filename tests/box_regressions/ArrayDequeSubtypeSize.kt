// A dependency subtype of `Collection` that declares its own `size`: the selected declaration is
// `ArrayDeque`'s, not the interface's, so it runs the library's own body.
fun count(values: ArrayDeque<String>): Int = values.size

fun box(): String {
    val values = ArrayDeque<String>()
    if (count(values) != 0) return "fail empty"
    values.addLast("a")
    values.addFirst("b")
    if (count(values) != 2) return "fail size"
    return "OK"
}
