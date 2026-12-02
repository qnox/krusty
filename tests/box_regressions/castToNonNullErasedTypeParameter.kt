// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: an unchecked cast of null to a type parameter bounded by `Any` throws on the
// JVM and on Native; kotlinc-wasm accepts it (`NullCastToNonNullTypeParameterIsUnchecked`).
fun <T : Any> nonNullErased(value: Any?): T = value as T

fun box(): String {
    try { nonNullErased<Any>(null); return "erased non-null" }
    catch (expected: NullPointerException) {}
    return "OK"
}
