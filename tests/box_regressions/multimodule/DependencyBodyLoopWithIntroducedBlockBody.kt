// A loop body written without braces is one statement, and a statement the compiler wraps in a
// block of its own (a `when` with a subject, a postfix increment, a compound assignment, a safe
// call) is lowered like any other expression when a dependency's body is read from its KLIB.
// MODULE: lib
class Sink {
    var calls = 0
    fun hit() { calls++ }
}

fun subjectWhen(limit: Int): Int {
    var i = 0
    var odd = 0
    while (i < limit) when (i % 2) {
        0 -> i++
        else -> { odd++; i++ }
    }
    return odd
}

fun postfix(limit: Int): Int {
    var i = 0
    while (i < limit) i++
    return i
}

fun compound(limit: Int): Int {
    var i = 0
    var sum = 0
    while (i < limit) sum += i++
    return sum
}

fun safeCall(sink: Sink?, times: Int): Int {
    var i = 0
    while (i++ < times) sink?.hit()
    return sink?.calls ?: -1
}

fun doWhileWhen(limit: Int): Int {
    var i = 0
    do when (i) {
        0 -> i += 2
        else -> i += 1
    } while (i < limit)
    return i
}

// MODULE: main(lib)
fun box(): String {
    if (subjectWhen(10) != 5) return "subject when ${subjectWhen(10)}"
    if (postfix(7) != 7) return "postfix ${postfix(7)}"
    if (compound(5) != 10) return "compound ${compound(5)}"
    val sink = Sink()
    if (safeCall(sink, 3) != 3) return "safe call ${safeCall(sink, 3)}"
    if (safeCall(null, 3) != -1) return "null safe call"
    if (doWhileWhen(5) != 5) return "do-while when ${doWhileWhen(5)}"
    return "OK"
}
