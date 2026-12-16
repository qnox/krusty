// A library body runs a lambda whose receiver restricts suspension (the body of a
// `DeepRecursiveFunction`), on every lane (on Native and Wasm the bodies are lowered from the
// library's KLIB).
// MODULE: lib
fun sumTo(limit: Int): Int {
    val sum = DeepRecursiveFunction<Int, Int> { n ->
        if (n == 0) 0 else n + callRecursive(n - 1)
    }
    return sum(limit)
}

// MODULE: main(lib)
fun box(): String {
    val total = sumTo(10)
    return if (total == 55) "OK" else "total=$total"
}
