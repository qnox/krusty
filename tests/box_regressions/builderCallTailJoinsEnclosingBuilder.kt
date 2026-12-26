import kotlin.experimental.ExperimentalTypeInference

class Foo<T> {
    val items = mutableListOf<Any?>()
    fun add(x: T) {
        items.add(x)
    }
}

@OptIn(ExperimentalTypeInference::class)
fun <K1> outer(builder: Foo<K1>.() -> Foo<K1>): Foo<K1> = Foo<K1>().apply { builder() }

@OptIn(ExperimentalTypeInference::class)
fun <K2> inner(builder: Foo<K2>.() -> Unit): Foo<K2> = Foo<K2>().apply(builder)

val joined = outer {
    add(null)
    inner {
        add("")
    }
}

val plain = outer {
    add("x")
    inner {
        add("y")
    }
}

// The inner call has no constraint of its own: its variable is the builder's.
val unconstrained = outer {
    add(null)
    inner {}
}

fun box(): String {
    if (joined.items != listOf<Any?>(null)) return "joined: " + joined.items
    if (plain.items != listOf<Any?>("x")) return "plain: " + plain.items
    if (unconstrained.items != listOf<Any?>(null)) return "unconstrained: " + unconstrained.items
    return "OK"
}
