// An anonymous function takes no receiver label from the call it is passed to, but `return@call`
// inside it still returns from the function itself.

fun notInline(block: (Int) -> String): String = block(1)

fun box(): String {
    val mapped = listOf(1, 2).map(fun(i: Int): Int {
        if (i == 1) return@map 10
        return i
    })
    val named = notInline(fun(i: Int): String {
        return@notInline "v$i"
    })
    return if (mapped == listOf(10, 2) && named == "v1") "OK" else "$mapped $named"
}
