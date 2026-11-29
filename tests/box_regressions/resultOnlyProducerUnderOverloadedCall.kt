// A result-only producer (`emptySequence()`) passed to an overloaded call stays open until the
// enclosing call is selected, as in kotlinc: the value overload is chosen over the lambda overload,
// for a top-level and a companion call, and the explicit type argument types the producer.
// A completed argument still needs a real subtype: `Holder<*>` does not fit the member
// `Map.get(Holder<Holder<*>>)`, so `data[...]` takes the stdlib extension `Map<out K, V>.get`.
// An inner implicit receiver whose `key` does not apply leaves the search to an outer receiver or
// a member extension, which then supplies the producer's expectation.

class Delegate<T>(val value: T?)

fun <T> key(defaultValue: T? = null, isTransient: Boolean = false): Delegate<T> = Delegate(defaultValue)
fun <T> key(getDefaultValue: () -> T?, isTransient: Boolean = false): Delegate<T> = Delegate(getDefaultValue())

class Keys {
    companion object {
        fun <T> key(defaultValue: T? = null, isTransient: Boolean = false): Delegate<T> = Delegate(defaultValue)
        fun <T> key(getDefaultValue: () -> T?, isTransient: Boolean = false): Delegate<T> =
            Delegate(getDefaultValue())
    }
}

val topLevel = key<Sequence<String>>(emptySequence())
val companion = Keys.key<Sequence<String>>(emptySequence())

class Inner {
    fun key(index: Int): Delegate<Int> = Delegate(index)
}

class Outer {
    fun <T> key(defaultValue: T? = null, isTransient: Boolean = false): Delegate<T> = Delegate(defaultValue)
    fun <T> key(getDefaultValue: () -> T?, isTransient: Boolean = false): Delegate<T> = Delegate(getDefaultValue())
}

class Extensions {
    fun <T> Inner.key(defaultValue: T? = null, isTransient: Boolean = false): Delegate<T> = Delegate(defaultValue)
    fun <T> Inner.key(getDefaultValue: () -> T?, isTransient: Boolean = false): Delegate<T> =
        Delegate(getDefaultValue())
}

fun Outer.fromOuter(): Delegate<Sequence<String>> = with(Inner()) { key<Sequence<String>>(emptySequence()) }

fun Extensions.fromMemberExtension(): Delegate<Sequence<String>> =
    with(Inner()) { key<Sequence<String>>(emptySequence()) }

data class Holder<T>(val data: T)

val stored: Holder<Holder<*>> = Holder(Holder(1))
val map: Map<Holder<Holder<*>>, Int> = mapOf(stored to 7)
val probe = Holder(Holder(1))

fun indexed(): Int? = map[probe as Holder<*>]

fun box(): String {
    val first: Sequence<String>? = topLevel.value
    if (first?.count() != 0) return "FAIL top-level"
    val second: Sequence<String>? = companion.value
    if (second?.count() != 0) return "FAIL companion"
    if (indexed() != 7) return "FAIL indexed"
    if (Outer().fromOuter().value?.count() != 0) return "FAIL outer receiver"
    if (Extensions().fromMemberExtension().value?.count() != 0) return "FAIL member extension"
    return "OK"
}
