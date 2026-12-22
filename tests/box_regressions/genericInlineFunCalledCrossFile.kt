// The `boxingOptimization/nullCheck.kt` shape from the Kotlin box corpus — the top survey bucket
// (`emit: emit_all bailed`): an inline-only `lib.kt` emitted nothing, so the cross-file call in
// `main.kt` had no callee to link against.
// FILE: Lib.kt
inline fun <R, T> foo(x: R?, y: R?, block: (R?) -> T): T {
    if (x == null) {
        return block(x)
    } else {
        return block(y)
    }
}
// FILE: Main.kt
fun box(): String {
    val r = foo(1, 2) { x -> if (x != null) 3 else 4 }
    return if (r == 3) "OK" else "fail: $r"
}
