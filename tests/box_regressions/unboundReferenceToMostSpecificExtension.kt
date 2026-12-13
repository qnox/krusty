// WITH_STDLIB
fun CharSequence.describe(): String = "sequence"
fun String.describe(): String = "string"

val describeString = String::describe
val reversed = String::reversed

fun box(): String {
    if (describeString("a") != "string") return "FAIL describe: ${describeString("a")}"
    if (reversed("abc") != "cba") return "FAIL reversed"
    return "OK"
}
