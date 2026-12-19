// A generic call whose unchecked result is a `Long`, asserted into an `Int`. The JVM reads the
// reference through `Number`; kotlinc-wasm asks for the `Int` box first and throws.
@Suppress("UNCHECKED_CAST")
fun <T> f() = 1L as T
fun box(): String {
    val x: Int = f()!!
    return if (x == 1) "OK" else "fail: $x"
}
