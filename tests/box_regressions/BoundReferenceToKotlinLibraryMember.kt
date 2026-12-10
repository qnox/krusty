// A bound reference whose adapter calls a Kotlin library member with no parameter of its own among
// the operands is line-marked where the call starts, as for a Java member.
fun <T> call(f: () -> T): T = f()

fun box(): String {
    val values = listOf("O", "K")
    if (call(values::first) != "O") return "fail 1"
    if (call(values::last) != "K") return "fail 2"
    if (call("OK"::length) != 2) return "fail 3"
    return "OK"
}
