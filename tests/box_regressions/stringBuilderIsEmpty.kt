// `StringBuilder` has the members of `kotlin.CharSequence`. The `isEmpty()` that `java.lang.CharSequence`
// has since Java 15 is not one of them, so the call is the Kotlin extension.
fun describe(text: StringBuilder): String = if (text.isEmpty()) "empty" else text.toString()

fun box(): String {
    val text = StringBuilder()
    if (describe(text) != "empty") return describe(text)
    text.append("O").append('K')
    if (text.isEmpty() || !text.isNotEmpty()) return "not empty"
    return describe(text)
}
