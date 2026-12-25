// A lambda argument carrying a non-local `return` preserves its inline-frame target across a
// sibling-file splice (storeStackBeforeInline/unreachableMarker.kt).
// FILE: Lib.kt
inline fun bar(block: () -> String): String {
    return block()
}
inline fun bar2(): String {
    return bar { return "OK" }
}
// FILE: Main.kt
fun box(): String = bar2()
