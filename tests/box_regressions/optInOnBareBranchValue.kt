// WITH_STDLIB
@RequiresOptIn
annotation class Unfinished

@Unfinished
fun answer() = 1

@Unfinished
class Counter {
    fun next() = 2
}

fun pick(kind: String): Int = when (kind) {
    "function" -> @OptIn(Unfinished::class) answer()
    "member" -> @OptIn(Unfinished::class) Counter().next()
    else -> 0
}

fun choose(flag: Boolean): Int = if (flag) @OptIn(Unfinished::class) answer() else 0

fun box(): String {
    if (pick("function") != 1) return "fail function"
    if (pick("member") != 2) return "fail member"
    if (pick("none") != 0) return "fail else"
    if (choose(true) != 1) return "fail if"
    return "OK"
}
