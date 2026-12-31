fun <T, R> apply(x: T, f: (T) -> R): R = f(x)

fun foo(i: Int): String = "int $i"
fun foo(s: String): String = "string $s"

fun pick(b: Byte): String = "byte $b"

object Receiver {
    fun pick(b: Byte): String = "member byte $b"
}

fun <T> choose(x: T, f: (T) -> String): String = f(x)

val fromInt = apply(1, ::foo)
val fromString = apply("hello", ::foo)
val fromByte = choose(1, ::pick)
val fromMember = choose(1, Receiver::pick)

fun box(): String {
    if (fromInt != "int 1") return "FAIL int: $fromInt"
    if (fromString != "string hello") return "FAIL string: $fromString"
    if (fromByte != "byte 1") return "FAIL byte: $fromByte"
    if (fromMember != "member byte 1") return "FAIL member: $fromMember"
    return "OK"
}
