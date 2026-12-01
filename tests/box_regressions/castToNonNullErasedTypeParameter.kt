// FIX_KOTLINC_DEFECTS: WasmNonNullTypeParameterCastAcceptsNull
// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
// A non-null cast to a type parameter bounded by `Any` rejects null with `NullPointerException`.
// kotlinc-wasm does not check it and, once checked, rejects it as a class cast; the directives
// above give the JVM's answer.
fun <T : Any> nonNullErased(value: Any?): T = value as T

fun box(): String {
    try { val seen: Any? = nonNullErased<Any>(null); return "erased non-null $seen" }
    catch (expected: NullPointerException) {}
    return "OK"
}
