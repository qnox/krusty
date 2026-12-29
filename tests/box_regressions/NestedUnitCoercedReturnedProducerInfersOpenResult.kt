// A generic call returned (not just tailed) from a lambda nested in a `Unit`-coerced one takes
// `Unit` from the coercion, through the enclosing call that is itself such a tail.
@Suppress("UNCHECKED_CAST")
fun <T> produce(): T = Unit as T

fun inner(): Unit = run outer@{
    run inner@{
        return@inner produce()
    }
}

fun outer(): Unit = run outer@{
    run inner@{
        return@outer produce()
    }
}

fun unlabelled(): Unit = run {
    run {
        return@run produce()
    }
}

fun box(): String {
    inner()
    outer()
    unlabelled()
    return "OK"
}
