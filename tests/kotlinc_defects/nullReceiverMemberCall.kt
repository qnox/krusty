interface Named {
    fun name(): String
}

// `get` hands back its `null` as a `T`: the cast is erased, so only the call on the result can fail.
class Holder<T>(private val value: Any?) {
    @Suppress("UNCHECKED_CAST")
    fun get(): T = value as T
}

fun box(): String =
    try {
        Holder<Named>(null).get().name()
    } catch (e: NullPointerException) {
        "NullPointerException"
    }
