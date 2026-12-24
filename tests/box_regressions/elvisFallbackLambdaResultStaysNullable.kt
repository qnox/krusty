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
    if (parent(null, 3) == 3L && parent(null, 0) == -1L && parent(Info(9), 0) == 9L && nonNull(null) == 7L) "OK"
    else "fail"
