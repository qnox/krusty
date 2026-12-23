import kotlin.coroutines.*

private suspend fun runSuspendDirect(): Int {
    var count = 0
    (suspend {
        count += 10
    })()
    return count
}

private fun runSuspend(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var total = 1

    { delta: Int ->
        total += delta
    }(2)
    if (total != 3) return "direct: $total"

    "abcd".(fun String.(extra: Int) {
        total += length + extra
    })(5)
    if (total != 12) return "receiver: $total"

    var suspendTotal = 0
    runSuspend {
        suspendTotal = runSuspendDirect()
    }
    if (suspendTotal != 10) return "suspend: $suspendTotal"

    val strings = Array(3) { i ->
        total += i
        "item:$i:$total"
    }
    if (total != 15 || strings[2] != "item:2:15") return "array: $total:${strings[2]}"

    val ints = IntArray(3) { i ->
        total += i + 1
        total
    }
    if (total != 21 || ints[2] != 21) return "intArray: $total:${ints[2]}"

    var shared = 1
    var escaping: () -> Int = { 0 }
    {
        fun addLocal(step: Int) {
            shared += step
        }
        escaping = {
            shared += 10
            shared
        }
        addLocal(4)
    }()
    if (shared != 5) return "nested-before: $shared"
    val after = escaping()
    if (after != 15 || shared != 15) return "nested-after: $after:$shared"

    return "OK"
}
