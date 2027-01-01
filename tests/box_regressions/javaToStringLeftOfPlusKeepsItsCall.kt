// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: only a Java `toString()` results in a platform `String!`.
// The receiver of a `+` keeps its Java `toString()` call; every other operand appends the value.
fun applied() = StringBuilder().apply { append("k") }.toString() + "s"

fun left(x: StringBuilder) = x.toString() + "s" + "t"

fun explicit(x: StringBuilder) = x.toString().plus("s")

fun grouped(x: StringBuilder) = "s" + (x.toString() + "t")

fun appended(x: StringBuilder) = "s" + x.toString()

fun template(x: StringBuilder) = "${x.toString()}s"

fun kotlinReceiver(x: Any) = x.toString() + "s"

fun box(): String {
    val k = StringBuilder("k")
    val result = listOf(
        applied(),
        left(k),
        explicit(k),
        grouped(k),
        appended(k),
        template(k),
        kotlinReceiver(1),
    ).joinToString()
    return if (result == "ks, kst, ks, skt, sk, ks, 1s") "OK" else "Fail: $result"
}
