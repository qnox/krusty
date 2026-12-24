// Scalar and reference value-class bounds in top-level and member defaults.
// Same-file and cross-file callers supply and omit the boxed parameter.
// FILE: Library.kt
package valueclassbounds

OPTIONAL_JVM_INLINE_ANNOTATION
value class Digit(val value: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val value: String)

fun <T : Digit> pick(first: T, second: T = first, suffix: String = ""): String =
    "${first.value}:${second.value}$suffix"

@Suppress("UNCHECKED_CAST")
fun <T : Text> text(value: T = Text("OK") as T): String = value.value

class Host(private val prefix: Int) {
    fun <T : Digit> pick(first: T, second: T = first, suffix: String = ""): String =
        "$prefix/${first.value}:${second.value}$suffix"
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineHost(val prefix: Int) {
    fun <T : Digit> pick(first: T, second: T = first, suffix: String = ""): String =
        "$prefix/${first.value}:${second.value}$suffix"
}

fun localCall(): String =
    pick(Digit(1)) + pick(Digit(2), Digit(3)) +
        Host(1).pick(Digit(2)) + InlineHost(2).pick(Digit(3))

// FILE: Use.kt
package valueclassbounds

fun box(): String {
    val result = localCall() + pick(Digit(4)) + pick(Digit(5), Digit(6)) + text<Text>() +
        Host(3).pick(Digit(4), Digit(5)) + InlineHost(4).pick(Digit(5), Digit(6))
    return if (result == "1:12:31/2:22/3:34:45:6OK3/4:54/5:6") "OK" else result
}
