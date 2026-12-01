// FIX_KOTLINC_DEFECTS: NullCastToNonNullTypeParameterIsUnchecked
// A null cast to a type parameter bounded by `Any` throws a NullPointerException.
fun <T : Any> nonNullErased(value: Any?): T = value as T

fun box(): String {
    try { nonNullErased<Any>(null); return "erased non-null" }
    catch (expected: NullPointerException) {}
    return "OK"
}
