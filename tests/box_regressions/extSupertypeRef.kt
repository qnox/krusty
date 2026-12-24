fun foo(a: Int.() -> String): String = a(1)
fun Number.test1(): String = "O"
fun test2(a: Number): String = "K"

fun box(): String = foo(Number::test1) + foo(::test2)
