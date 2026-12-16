// FILE: Lib.kt
fun zap(s: String) = s
inline fun tryZap(string: String, fn: (String) -> String) =
    fn(try { zap(string) } catch (e: Exception) { "" })

// FILE: Main.kt
fun box(): String = tryZap("OK") { it }
