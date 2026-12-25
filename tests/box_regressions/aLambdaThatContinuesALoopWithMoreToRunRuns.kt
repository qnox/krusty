// A `continue` the loop body runs on after. The bytes are not compared: the MethodInliner port
// threads the lambda's conditional exit straight to the loop where kotlinc keeps a `goto` behind
// it, the same against a library's compiled body.
// FILE: Declaration.kt
inline fun foo(block: () -> Unit) { block() }

inline fun value(block: () -> Int): Int = block()

inline fun run2(block: () -> Unit) = block()
// FILE: Caller.kt
fun box(): String {
    var odd = 0
    for (i in 1..5) {
        foo { if (i % 2 == 0) continue }
        odd += i
    }
    return if (odd == 9) "OK" else "odd $odd"
}
