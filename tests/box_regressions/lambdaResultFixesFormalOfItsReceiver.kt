class Holder<T>(val value: T?)

fun <K> build(configure: Holder<K>.() -> Holder<K>): Holder<K> = Holder<K>(null).configure()

fun <K> nested(configure: Holder<K>.() -> Unit): Holder<K> = Holder<K>(null).apply(configure)

val direct = build { Holder<String>("OK") }
val viaNested = build { nested<String> { } }

fun box(): String = direct.value ?: "fail"
