// A `@LowPriorityInOverloadResolution` member yields to an applicable extension at any later tower
// level, and answers when nothing else applies.

interface Builder<in R> {
    @Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
    @kotlin.internal.LowPriorityInOverloadResolution
    @Deprecated("Replaced", level = DeprecationLevel.ERROR)
    fun onTimeout(time: Long, block: () -> R): String = "member"
}

@Suppress("EXTENSION_SHADOWED_BY_MEMBER")
fun <R> Builder<R>.onTimeout(time: Long, block: () -> R): String = "O"

fun <R> Builder<R>.onTimeout(text: String, block: () -> R): String = onTimeout(1L, block)

interface Plain {
    @Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
    @kotlin.internal.LowPriorityInOverloadResolution
    fun only(): String = "K"
}

fun box(): String {
    val builder = object : Builder<Int> {}
    val explicit = builder.onTimeout(1L) { 1 }
    val implicit = builder.onTimeout("") { 1 }
    if (implicit != "O") return implicit
    with(builder) {
        if (onTimeout(1L) { 1 } != "O") return "with"
    }
    return explicit + object : Plain {}.only()
}
