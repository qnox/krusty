OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)
data class ZPair(val a: Z, val b: Int)

fun check(zp: ZPair): String {
    val (a: Any, b: Int?) = zp
    val f: () -> Any = { a }
    return "$a:$b:${f()}"
}

fun box(): String {
    val result = check(ZPair(Z(11), 22))
    return if (result == "Z(x=11):22:Z(x=11)") "OK" else result
}
