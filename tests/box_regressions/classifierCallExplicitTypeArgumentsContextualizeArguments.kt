// A call qualified by a classifier (its companion's member, an object's member) applies its explicit
// type arguments to every argument before inference, as a top-level call does: the producer
// `emptySequence()` is typed `Sequence<String>`, so the declaration's inferred type keeps `String`.

class Delegate<T>(val value: T?)

class Keys {
    companion object {
        fun <T> key(defaultValue: T? = null): Delegate<T> = Delegate(defaultValue)
    }
}

object Registry {
    fun <T> key(defaultValue: T? = null): Delegate<T> = Delegate(defaultValue)
}

val fromCompanion = Keys.key<Sequence<String>>(emptySequence())
val fromCompanionList = Keys.key<List<String>>(listOf())
val fromObject = Registry.key<Sequence<String>>(emptySequence())

fun inferred() = Keys.key<List<String>>(emptyList())

fun box(): String {
    val first: Sequence<String>? = fromCompanion.value
    if (first?.count() != 0) return "FAIL companion"
    if (fromCompanionList.value?.isEmpty() != true) return "FAIL companion list"
    if (fromObject.value?.count() != 0) return "FAIL object"
    if (inferred().value?.size != 0) return "FAIL inferred"
    return "OK"
}
