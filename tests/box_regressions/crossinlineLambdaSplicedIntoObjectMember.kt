// WITH_STDLIB
var seen = 0

inline fun foo(x: Int, crossinline action: (Int) -> Unit): () -> Unit = object : () -> Unit {
    override fun invoke() = action(x)
}

fun box(): String {
    val f = foo(1) { seen = it + 1 }
    f()
    return if (seen == 2) "OK" else "FAIL: $seen"
}
