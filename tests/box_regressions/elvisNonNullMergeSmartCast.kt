// The right operand of an elvis runs only when the left one produced null, so asserting the same
// value there never completes. Either way the value is not null after the elvis, and a read of
// the `String?` needs no cast.

fun asserted(x: String?): Int {
    val z = x ?: x!!
    return x.length + z.length
}

fun assertedThenCalled(x: String?): Int {
    val z = x ?: x!!.substring(1)
    return x.length + z.length
}

fun box(): String {
    if (asserted("ab") != 4) return "fail asserted"
    if (assertedThenCalled("ab") != 4) return "fail call"
    return "OK"
}
