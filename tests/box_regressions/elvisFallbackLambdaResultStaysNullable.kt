class Info(val pid: Long)

fun <T> runIt(body: () -> T): T = body()

fun lookup(pid: Long): Info? = if (pid > 0) Info(pid) else null

fun parent(cached: Info?, pid: Long): Long {
    val info = cached ?: runIt { lookup(pid) }
    return info?.pid ?: -1
}

fun nonNull(cached: Info?): Long {
    val info = cached ?: runIt { Info(7) }
    return info.pid
}

fun box(): String =
    if (parent(null, 3) == 3L && parent(null, 0) == -1L && parent(Info(9), 0) == 9L && nonNull(null) == 7L && literalFallbacksBox()) "OK"
    else "fail"

fun take(x: Long) = x

fun literalFallbacks(n: Long?, m: Int?): Long {
    val plain = n ?: 0
    val declared: Long = n ?: 0
    val argument = take(n ?: 0)
    val narrow = m ?: 0
    return plain + declared + argument + narrow
}

fun literalFallbacksBox(): Boolean = literalFallbacks(null, null) == 0L && literalFallbacks(2L, 3) == 9L
