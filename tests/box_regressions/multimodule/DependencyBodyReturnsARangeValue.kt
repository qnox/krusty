// A dependency body that returns a range itself, not a loop over it, keeps the range construction
// that counted-loop preparation cannot consume. On Native and Wasm the body is lowered from the
// library's KLIB, so the target must build the range through the selected library declaration.
// MODULE: lib
fun firstBounds(start: Int, end: Int): IntRange = start..end

fun secondBounds(start: Int, end: Int): IntRange = start..end

// MODULE: main(lib)
fun box(): String {
    val first = firstBounds(1, 3)
    val second = secondBounds(2, 5)
    if (first.first != 1 || first.last != 3) return "first: ${first.first}..${first.last}"
    if (second.first != 2 || second.last != 5) return "second: ${second.first}..${second.last}"
    return "OK"
}
