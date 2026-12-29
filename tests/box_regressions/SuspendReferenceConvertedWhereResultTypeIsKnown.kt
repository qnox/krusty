fun len(s: String): Int = s.length
suspend fun slen(s: String): Int = s.length

val direct: suspend (String) -> Int = ::len
val parenthesized: suspend (String) -> Int = (::len)
val branches: suspend (String) -> Int = if (true) ::len else ::len
val suspendResult: suspend (String) -> Int = run { ::slen }
val declaredResult: () -> suspend (String) -> Int = { ::len }
val anonymousResult: () -> suspend (String) -> Int = fun(): suspend (String) -> Int { return ::len }

fun take(block: () -> suspend (String) -> Int): () -> suspend (String) -> Int = block

fun box(): String {
    take { ::len }
    take { return@take ::len }
    if (declaredResult().hashCode() == 0 && anonymousResult().hashCode() == 0) return "unused"
    return "OK"
}
