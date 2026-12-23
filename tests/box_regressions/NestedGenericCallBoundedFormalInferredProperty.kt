private val WORDS = listOf("ab", "cd", "ae")

private val FIRST_CHARS = WORDS.mapTo(mutableSetOf()) { it[0] }
private val COLLECTED = WORDS.toCollection(mutableListOf())
private val LENGTHS = WORDS.associateTo(mutableMapOf()) { it to it.length }

fun <T, C : MutableCollection<in T>> List<T>.collectInto(destination: C): C {
    destination.addAll(this)
    return destination
}

fun <T, C : MutableCollection<in T>> List<T>.collectOpt(destination: C?): C? {
    destination?.addAll(this)
    return destination
}

class BoundedHolder<T>(private val value: T) {
    fun put(x: T): T = x
    fun take(): T = value
}

fun <R> produce(seed: R): R = seed

fun <A : MutableCollection<String>> putCallerOwned(box: BoundedHolder<A>, seed: A) =
    box.put(produce(seed))

fun <T : MutableCollection<String>> putShadowedOwned(box: BoundedHolder<T>, seed: T) =
    box.put(produce(seed))

private val INTO = WORDS.collectInto(mutableSetOf())
private val INTO_OPT = WORDS.collectOpt(mutableSetOf())

fun box(): String {
    if (FIRST_CHARS != setOf('a', 'c')) return "mapTo"
    if (!FIRST_CHARS.contains('a')) return "typed"
    if (COLLECTED != WORDS) return "toCollection"
    if (LENGTHS["cd"] != 2) return "associateTo"
    if (INTO.size != 3) return "collectInto"
    if (INTO_OPT?.size != 3) return "collectOpt"
    val callerSeed = mutableSetOf("x")
    val ownedResult: MutableSet<String> = putCallerOwned(BoundedHolder(callerSeed), callerSeed)
    if (ownedResult.size != 1) return "callerOwned"
    val shadowedResult: MutableSet<String> = putShadowedOwned(BoundedHolder(callerSeed), callerSeed)
    if (shadowedResult.size != 1) return "shadowedOwned"
    return "OK"
}
