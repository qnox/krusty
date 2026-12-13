// WITH_STDLIB
// `mapNotNullTo(this)` inside `buildSet` fixes the builder element from the transform.
// The expression-body form and the local form are the same destination: `MutableSet<E>`.

fun ids(names: List<String?>): Set<String> = buildSet {
    names.mapNotNullTo(this) { it }
}

fun localIds(names: List<String?>): Set<String> {
    val ids = buildSet {
        names.mapNotNullTo(this) { it }
    }
    return ids
}

fun twice(names: List<String?>): Set<String> {
    val ids = buildSet {
        names.mapNotNullTo(this) { it }
        names.mapNotNullTo(this) { it }
    }
    return ids
}

fun <C : Number> pickNumber(value: C): Int = 0
fun <T> pickNumber(value: MutableSet<T>): String = "set"

fun chosen(names: List<String?>): String {
    var text = ""
    buildSet {
        names.mapNotNullTo(this) { it }
        text = pickNumber(this)
    }
    return text
}

fun box(): String {
    val names = listOf("a", null, "b")
    val expected = setOf("a", "b")
    if (ids(names) != expected) return "fail expression"
    if (localIds(names) != expected) return "fail local"
    if (twice(names) != expected) return "fail twice"
    if (chosen(names) != "set") return "fail chosen"
    return "OK"
}
