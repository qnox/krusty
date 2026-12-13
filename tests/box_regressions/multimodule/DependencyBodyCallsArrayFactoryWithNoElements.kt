// A dependency body that calls an array factory with no elements (`arrayOf()`, `intArrayOf()`)
// passes an empty pack, on every lane: on Native and Wasm the body is lowered from the library's
// KLIB.
// MODULE: lib
fun emptyNames(): Array<String> = arrayOf()

fun emptyCounts(): IntArray = intArrayOf()

// MODULE: main(lib)
fun box(): String {
    if (emptyNames().size != 0) return "names: ${emptyNames().size}"
    if (emptyCounts().size != 0) return "counts: ${emptyCounts().size}"
    return "OK"
}
