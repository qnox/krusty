fun foo(b: (Any, Array<String>) -> String): String = b("O", arrayOf("K"))
fun of(vararg args: Any): String =
    args[0].toString() + (args[1] as Array<String>)[0].toString()

fun box(): String = foo(::of)
