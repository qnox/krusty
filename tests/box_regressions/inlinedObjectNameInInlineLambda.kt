// WITH_STDLIB
inline fun <T, R> wrap(t: T, block: T.() -> R): R = t.block()

inline fun <T, R> pass(t: T, block: (T) -> R): R = block(t)

inline fun defer(crossinline f: () -> String): () -> String = object : () -> String {
    override fun invoke(): String = f()
}

fun withReceiver(): String = wrap("a") {
    val d = defer { this + "b" }
    d()
}

fun withParameter(): String = pass("c") {
    val d = defer { it + "d" }
    d()
}

fun box(): String {
    if (withReceiver() != "ab") return "Fail receiver: ${withReceiver()}"
    if (withParameter() != "cd") return "Fail parameter: ${withParameter()}"
    return "OK"
}
