// A dependency subtype of `MutableCollection` that declares its own `add` and `clear`: the selected
// declarations are `ArrayDeque`'s, not the interface's, so each runs the library's own body.
fun wipe(values: ArrayDeque<String>) = values.clear()

fun grow(values: ArrayDeque<String>) = values.add("x")

fun box(): String {
    val values = ArrayDeque<String>()
    if (!grow(values) || !grow(values)) return "fail add"
    if (values.size != 2 || values.first() != "x") return "fail content: $values"
    wipe(values)
    if (values.size != 0 || values.isNotEmpty()) return "fail clear: $values"
    return "OK"
}
