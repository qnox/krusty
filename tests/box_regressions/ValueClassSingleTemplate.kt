// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val value: Int)

fun plain(z: Z) = "$z"
fun nullable(z: Z?) = "$z"
fun unsigned(u: UInt) = "$u"

fun box(): String {
    if (plain(Z(1)) != "Z(value=1)") return plain(Z(1))
    if (nullable(Z(2)) != "Z(value=2)") return nullable(Z(2))
    if (nullable(null) != "null") return nullable(null)
    if (unsigned(3u) != "3") return unsigned(3u)
    return "OK"
}
