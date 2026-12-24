// FIX_KOTLINC_DEFECTS: NullCastToNonNullTypeParameterIsUnchecked
fun <T : Any> nonNullErased(value: Any?): String {
    val kept: T = value as T
    return "erased non-null"
}

fun box(): String {
    try { return nonNullErased<Any>(null) }
    catch (expected: NullPointerException) {}
    return "OK"
}
