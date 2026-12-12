private val WORDS = listOf("ab", "cd", "ae")

private val FIRST_CHARS = WORDS.mapTo(mutableSetOf()) { it[0] }
private val COLLECTED = WORDS.toCollection(mutableListOf())
private val LENGTHS = WORDS.associateTo(mutableMapOf()) { it to it.length }

fun <T, C : MutableCollection<in T>> List<T>.collectInto(destination: C): C {
    destination.addAll(this)
    return destination
}

private val INTO = WORDS.collectInto(mutableSetOf())

fun box(): String {
    if (FIRST_CHARS != setOf('a', 'c')) return "mapTo"
    if (!FIRST_CHARS.contains('a')) return "typed"
    if (COLLECTED != WORDS) return "toCollection"
    if (LENGTHS["cd"] != 2) return "associateTo"
    if (INTO.size != 3) return "collectInto"
    return "OK"
}
