// A library body that calls a function and leaves out its `vararg` passes an empty pack, as a
// source call does, on every lane: on Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
fun total(base: Int, vararg extra: Int): Int = base + extra.size * 100 + extra.sum()

fun callerOmitting(base: Int): Int = total(base)

fun callerPassing(base: Int): Int = total(base, 1, 2)

// MODULE: main(lib)
fun box(): String {
    val omitted = callerOmitting(5)
    val passed = callerPassing(5)
    return if (omitted == 5 && passed == 208) "OK" else "$omitted $passed"
}
