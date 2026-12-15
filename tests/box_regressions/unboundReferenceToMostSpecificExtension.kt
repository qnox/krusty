// WITH_STDLIB
fun CharSequence.describe(): String = "sequence"
fun String.describe(): String = "string"

val describeString = (String::describe)("a")
val reversed = (String::reversed)("abc")

fun box(): String {
    if (describeString != "string") return "FAIL describe: $describeString"
    if (reversed != "cba") return "FAIL reversed: $reversed"
    val ref = String::describe
    val rev = String::reversed
    if (ref("x") != "string") return "FAIL local ref: ${ref("x")}"
    if (rev("xy") != "yx") return "FAIL local rev"
    return "OK"
}
