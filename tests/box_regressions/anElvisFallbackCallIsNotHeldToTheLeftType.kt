// The left operand of `?:` is only one of the values the expression can have, so a fallback call
// keeps its own result type. A call with an open type parameter, a literal and a lambda still take
// theirs from the left operand.
fun <T> none(): List<T> = emptyList()

class Counter {
    var count = 0
}

fun valueOrRun(text: String?, counter: Counter): Any {
    val value = text ?: run { counter.count++ }
    return value
}

fun list(values: List<String>?): Int {
    val value = values ?: none()
    return value.size
}

fun long(value: Long?): Long {
    val result = value ?: 3
    return result
}

fun length(function: ((String) -> Int)?): Int {
    val result = function ?: { it.length }
    return result("ab")
}

fun box(): String {
    val counter = Counter()
    if (valueOrRun("a", counter) != "a") return "left"
    if (valueOrRun(null, counter) != 0) return "right"
    if (counter.count != 1) return "count ${counter.count}"

    return if (list(null) == 0 && long(null) == 3L && length(null) == 2) "OK" else "fail"
}
