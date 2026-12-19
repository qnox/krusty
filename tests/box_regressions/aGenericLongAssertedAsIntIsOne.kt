// IGNORE_NATIVE: optimizationMode=DEBUG
// FIX_KOTLINC_DEFECTS: GenericNumberAssertionChecksItsWrapper
// kotlinc-native's debug build checks the erased result as Int and throws; its optimized build
// reads it through Number, as the JVM does, so the Native oracle builds this program optimized.
// kotlinc-wasm asks for the Int box and throws, which krusty reproduces unless the quirk is fixed.
@Suppress("UNCHECKED_CAST")
fun <T> f() = 1L as T
fun box(): String {
    val x: Int = f()!!
    return if (x == 1) "OK" else "fail: $x"
}
