// FIX_KOTLINC_DEFECTS: NullCastToNonNullTypeParameterIsUnchecked
fun <T : Any> nonNullErased(value: Any?): T = value as T

fun box(): String {
    try { nonNullErased<Any>(null); return "erased non-null" }
    catch (expected: NullPointerException) {}
    return "OK"
}
