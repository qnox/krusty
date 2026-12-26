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
    if (parent(null, 3) == 3L && parent(null, 0) == -1L && parent(Info(9), 0) == 9L && nonNull(null) == 7L && literalFallbacksBox() && fallbackFormsBox()) "OK"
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

fun <T> same(x: T): T = x

fun <T> two(x: T, tag: String = "a"): T = x

fun fallbackForms(n: Long?, m: Long?, i: Int, c: Boolean): Long {
    val viaRun: Long = (n ?: runIt { 0 })
    val viaGeneric = n ?: same(0)
    val viaIf = n ?: if (c) 0 else 1
    val viaNested = n ?: same(same(0))
    val viaNamed = n ?: same(x = 0)
    val viaDefault = n ?: two(0)
    val ifNested = if (c) n else same(same(0))
    val ifNamed = if (c) n else same(x = 0)
    val ifDefault = if (c) n else two(0)
    val viaParens = n ?: (0)
    val viaChain = n ?: m ?: 0
    val joined = n ?: i
    val branchGeneric: Long = (if (c) n else same(0)) ?: 0
    val widened: Long = viaGeneric
    val sum: Long = viaRun + widened + viaIf + viaNested + viaNamed + viaDefault + (ifNested ?: 0) + (ifNamed ?: 0) + (ifDefault ?: 0) + viaParens + viaChain + branchGeneric
    return if (joined is Long) sum + joined else sum + (joined as Int)
}

fun fallbackFormsBox(): Boolean =
    fallbackForms(null, null, 5, true) == 5L &&
        fallbackForms(2L, 3L, 5, false) == 18L &&
        fallbackForms(null, 4L, 5, false) == 10L
