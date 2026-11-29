// A reified inline function returns a lambda that reads the call's enum constants. The call
// site's copy of the lambda reads Ver's; the declaration's own lambda is a template.
inline fun <reified T : Enum<T>> mk(): () -> Array<T> = { enumValues<T>() }

enum class Ver { A, B }

fun box(): String {
    val values = mk<Ver>()()
    return if (values.toList() == listOf(Ver.A, Ver.B)) "OK" else "FAIL: ${values.toList()}"
}
