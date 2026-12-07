// MODULE: library
// FILE: Library.kt
package fixture

class Counter {
    private var state = 0

    private inline fun loopOnState(block: (Int) -> Unit): Nothing {
        while (true) {
            block(state)
        }
    }

    fun makeCancelling(limit: Int): String {
        var cache: String? = null
        loopOnState { current ->
            if (cache == null) cache = "c$current"
            state = current + 1
            if (current >= limit) return cache + ":" + current
        }
    }
}

fun counted(times: Int): Int {
    var total = 0
    val add = { step: Int -> total += step }
    repeat(times) { add(it) }
    var deferred: Int
    deferred = total
    val read = { deferred * 2 }
    deferred += 1
    return read()
}

fun nested(): String {
    var log = ""
    val outer = {
        val inner = { log += "i" }
        inner()
        log += "o"
    }
    outer()
    outer()
    return log
}

fun assignedInPlace(flag: Boolean): String {
    val chosen: String
    run { chosen = if (flag) "yes" else "no" }
    return chosen
}

fun objectsShareVars(): String {
    var stored = 0
    val counter = object {
        fun read() = stored
        fun bump() {
            stored += 10
        }
    }
    stored = 2
    counter.bump()
    var seen = 0
    val inLambda = {
        val inner = object {
            fun read() = seen
        }
        seen = 1
        inner.read()
    }
    return "${counter.read()}:$stored:${inLambda()}"
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val cancelled = Counter().makeCancelling(3)
    if (cancelled != "c0:3") return "cancelled $cancelled"
    val counted = counted(4)
    if (counted != 14) return "counted $counted"
    val nested = nested()
    if (nested != "ioio") return "nested $nested"
    val assigned = assignedInPlace(true) + assignedInPlace(false)
    if (assigned != "yesno") return "assigned $assigned"
    val shared = objectsShareVars()
    return if (shared == "12:12:1") "OK" else "shared $shared"
}
