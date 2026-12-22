// WITH_STDLIB

class Runner(var ran: Int = 0) {
    fun run() {
        ran++
    }

    fun next(): Int = ++ran
}

class Holder(val runner: Runner?)

fun mark(log: StringBuilder) {
    log.append("null")
}

fun drainLoop(items: MutableList<Runner>): Int {
    var total = 0
    while (true) {
        val next = if (items.isEmpty()) null else items.removeAt(0)
        next?.run() ?: break
        total += next.ran
    }
    return total
}

fun drainChained(items: MutableList<Holder>): Int {
    var total = 0
    while (true) {
        val h = if (items.isEmpty()) null else items.removeAt(0)
        h?.runner?.run() ?: break
        total++
    }
    return total
}

fun fallbackUnit(r: Runner?, log: StringBuilder) {
    r?.run() ?: mark(log)
}

fun earlyReturn(r: Runner?, log: StringBuilder) {
    r?.run() ?: return
    log.append("after")
}

fun drainIntLoop(items: MutableList<Runner>): Int {
    var sum = 0
    while (true) {
        val next = if (items.isEmpty()) null else items.removeAt(0)
        val v = next?.next() ?: break
        sum += v
    }
    return sum
}

fun explicitUnitRhs(r: Runner?) {
    r?.run() ?: Unit
}

fun box(): String {
    val r1 = Runner(1)
    val r2 = Runner(2)
    val drained = drainLoop(mutableListOf(r1, r2))
    if (drained != 5 || r1.ran != 2 || r2.ran != 3) return "fail drainLoop: $drained"

    val c1 = Runner(0)
    val c2 = Runner(0)
    val chainCount = drainChained(mutableListOf(Holder(c1), Holder(c2), Holder(null), Holder(Runner(9))))
    if (chainCount != 2 || c1.ran != 1 || c2.ran != 1) return "fail drainChained: $chainCount"

    val log1 = StringBuilder()
    fallbackUnit(null, log1)
    fallbackUnit(c1, log1)
    if (log1.toString() != "null" || c1.ran != 2) return "fail fallbackUnit: $log1"

    val log2 = StringBuilder()
    earlyReturn(null, log2)
    earlyReturn(c2, log2)
    if (log2.toString() != "after" || c2.ran != 2) return "fail earlyReturn: $log2"

    val i1 = Runner(10)
    val i2 = Runner(20)
    val intSum = drainIntLoop(mutableListOf(i1, i2))
    if (intSum != 32) return "fail drainIntLoop: $intSum"

    explicitUnitRhs(null)
    explicitUnitRhs(c1)
    if (c1.ran != 3) return "fail explicitUnitRhs"

    return "OK"
}
