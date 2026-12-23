// Checked `try`/`finally` control flow in a retained inline body survives cross-file splicing.
// FILE: Lib.kt
fun zap(s: String) = s
inline fun tryZap(string: String, fn: (String) -> String) =
    fn(try { zap(string) } finally { zap(string) })
// FILE: Main.kt
fun box(): String = tryZap("OK") { it }
