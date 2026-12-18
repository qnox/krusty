// A dependency body reads a local declared nullable where a non-null value is expected, because
// the value stored in it is non-null (`val text: String? = ...; text.length`, and the same for a
// `var` after an assignment), on every lane: on Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
fun lengthOfInitialized(seed: String): Int {
    val text: String? = seed + "!"
    return text.length
}

fun lengthOfAssigned(seed: String): Int {
    var text: String? = null
    text = seed + "?"
    return text.length
}

// MODULE: main(lib)
fun box(): String {
    if (lengthOfInitialized("ab") != 3) return "initialized"
    if (lengthOfAssigned("abc") != 4) return "assigned"
    return "OK"
}
