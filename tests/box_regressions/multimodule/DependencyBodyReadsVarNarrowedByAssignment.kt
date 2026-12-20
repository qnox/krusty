// A dependency body reads a `var` declared nullable where a non-null value is expected, after an
// assignment of a non-null value, on every lane: on Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
fun lengthOfAssigned(seed: String): Int {
    var text: String? = null
    text = seed + "?"
    return text.length
}

// MODULE: main(lib)
fun box(): String {
    if (lengthOfAssigned("abc") != 4) return "assigned"
    return "OK"
}
