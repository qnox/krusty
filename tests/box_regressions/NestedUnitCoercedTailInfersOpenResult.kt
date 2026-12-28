// A generic call nested in the discarded tail of a lambda coerced to `Unit` takes `Unit` from
// the coercion through the enclosing call that is itself such a tail.
@Suppress("UNCHECKED_CAST")
fun <T> produce(): T = Unit as T

fun direct(): Unit = run { produce() }

fun nested(): Unit = run { run { produce() } }

val viaProperty: Unit = run { run { produce() } }

fun withStatement(): Unit = run {
    val seen = 1
    run { produce() }
}

fun box(): String {
    direct()
    nested()
    withStatement()
    return if (viaProperty == Unit) "OK" else "fail"
}
