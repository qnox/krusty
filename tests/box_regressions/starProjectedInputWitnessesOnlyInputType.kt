// WITH_STDLIB
// A star-projected argument lets an `@OnlyInputTypes` variable be `Any?`, so the call reaches the
// extension that the member's element type rules out.
fun same(elements: Collection<String>, other: Any?): Boolean {
    if (other == null || other !is Set<*>) return false
    return other.containsAll(elements) && elements.containsAll(other)
}

fun starArgument(elements: Collection<String>, other: Set<*>): Boolean = elements.containsAll(other)

fun box(): String {
    val result = "${same(listOf("a"), setOf("a"))} ${same(listOf("a"), "a")} " +
        "${starArgument(listOf("a", "b"), setOf("b"))} ${starArgument(listOf("a"), setOf(1))}"
    return if (result == "true false true false") "OK" else result
}
