class Outer {
    class Nested(val f: (String) -> String, val g: (Int) -> String)
}

fun local(): String {
    class Local(val f: (String) -> String, val g: (Int) -> String)
    val value = Local(g = { n -> "i" + n }, f = { s -> "s" + s })
    return if (value.f("a") == "sa" && value.g(2) == "i2") "OK" else "fail local"
}

fun nested(): String {
    val value = Outer.Nested(g = { n -> "i" + n }, f = { s -> "s" + s })
    return if (value.f("a") == "sa" && value.g(2) == "i2") "OK" else "fail nested"
}

fun call(f: (String) -> String, g: (Int) -> String) = f("a") + g(1)

fun function(): String = if (call(g = { n -> "i" + n }, f = { s -> "s" + s }) == "sai1") "OK" else "fail function"

fun box(): String {
    val l = local()
    if (l != "OK") return l
    val n = nested()
    if (n != "OK") return n
    return function()
}
