// A dependency body that loops over a stepped progression (`0 until n step 2`) visits each stepped
// value, on every lane: on Native and Wasm the body is lowered from the library's KLIB, where the
// progression is not a range literal.
// MODULE: lib
fun sumPairs(size: Int): Int {
    var total = 0
    for (index in 0 until size * 2 step 2) total += index
    return total
}

fun countDown(from: Int): Int {
    var total = 0
    for (index in from downTo 0 step 3) total += index
    return total
}

// MODULE: main(lib)
fun box(): String {
    if (sumPairs(4) != 12) return "pairs: ${sumPairs(4)}"
    if (countDown(10) != 22) return "down: ${countDown(10)}"
    return "OK"
}
