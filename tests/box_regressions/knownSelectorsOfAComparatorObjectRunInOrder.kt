// WITH_STDLIB

var log = ""

class Slot(val free: Long, val id: Int, val name: String?)

fun order(selectors: Array<(Slot) -> Comparable<*>?>): Comparator<Slot> = object : Comparator<Slot> {
    override fun compare(a: Slot, b: Slot): Int {
        for (fn in selectors) {
            val v1 = fn(a)
            val v2 = fn(b)
            val diff = compareValues(v1, v2)
            if (diff != 0) return diff
        }
        return 0
    }
}

fun knownSelectors(): Comparator<Slot> {
    val selectors = arrayOf<(Slot) -> Comparable<*>?>(
        { log += "f${it.id}"; it.free },
        { log += "i${it.id}"; it.id },
        { log += "n${it.id}"; it.name },
    )
    return object : Comparator<Slot> {
        override fun compare(a: Slot, b: Slot): Int {
            for (fn in selectors) {
                val v1 = fn(a)
                val v2 = fn(b)
                val diff = compareValues(v1, v2)
                if (diff != 0) return diff
            }
            return 0
        }
    }
}

fun writtenLater(): Pair<Comparator<Slot>, Array<(Slot) -> Comparable<*>?>> {
    val selectors = arrayOf<(Slot) -> Comparable<*>?>({ it.free }, { it.id })
    val order = object : Comparator<Slot> {
        override fun compare(a: Slot, b: Slot): Int {
            for (fn in selectors) {
                val diff = compareValues(fn(a), fn(b))
                if (diff != 0) return diff
            }
            return 0
        }
    }
    return order to selectors
}

fun failing(): Comparator<Slot> {
    val selectors = arrayOf<(Slot) -> Comparable<*>?>(
        { log += "a${it.id}"; it.free },
        { log += "b${it.id}"; if (it.id == 3) throw IllegalStateException("no key for ${it.id}") else it.id },
        { log += "c${it.id}"; it.name },
    )
    return object : Comparator<Slot> {
        override fun compare(a: Slot, b: Slot): Int {
            for (fn in selectors) {
                val diff = compareValues(fn(a), fn(b))
                if (diff != 0) return diff
            }
            return 0
        }
    }
}

fun mixedKinds(scale: Long): Comparator<Slot> {
    val selectors = arrayOf<(Slot) -> Comparable<*>?>(
        { it.free / scale },
        { it.name?.length },
        { it.free.toDouble() / 3 },
        { it.name },
        { it.id % 2 == 0 },
    )
    return object : Comparator<Slot> {
        override fun compare(a: Slot, b: Slot): Int {
            for (fn in selectors) {
                val diff = compareValues(fn(a), fn(b))
                if (diff != 0) return diff
            }
            return 0
        }
    }
}

fun perRound(): String {
    val out = StringBuilder()
    for (round in 1..3) {
        val selectors = arrayOf<(Slot) -> Comparable<*>?>({ it.free * round % 7 }, { -it.id })
        val order = object : Comparator<Slot> {
            override fun compare(a: Slot, b: Slot): Int {
                for (fn in selectors) {
                    val diff = compareValues(fn(a), fn(b))
                    if (diff != 0) return diff
                }
                return 0
            }
        }
        out.append(slots().sortedWith(order).joinToString("") { it.id.toString() }).append(' ')
    }
    return out.toString()
}

fun slots(): List<Slot> = listOf(
    Slot(5, 0, "e"), Slot(3, 1, null), Slot(5, 2, "d"), Slot(3, 3, "b"), Slot(9, 4, "a"), Slot(5, 5, "d"), Slot(-1, 6, null),
)

fun ids(order: Comparator<Slot>): String = slots().sortedWith(order).joinToString("") { it.id.toString() }

fun box(): String {
    val a = Slot(5, 0, "x")
    val b = Slot(5, 1, "x")
    val c = Slot(5, 0, null)
    val known = knownSelectors()
    val steps = StringBuilder()
    for ((left, right) in listOf(a to b, b to a, a to a, a to c, c to a, Slot(4, 9, "q") to a)) {
        log = ""
        steps.append(known.compare(left, right)).append(log).append(' ')
    }
    if (steps.toString() != "-1f0f1i0i1 1f1f0i1i0 0f0f0i0i0n0n0 1f0f0i0i0n0n0 -1f0f0i0i0n0n0 -1f9f0 ") return "steps: $steps"
    if (ids(known) != "6130254") return "known: ${ids(known)}"

    val (order, selectors) = writtenLater()
    val before = ids(order)
    selectors[0] = { -it.free }
    val after = ids(order)
    if (before != "6130254" || after != "4025136") return "written: $before $after"

    log = ""
    val failure = try {
        failing().compare(Slot(1, 3, "x"), Slot(1, 4, "y")).toString()
    } catch (e: IllegalStateException) {
        e.message
    }
    if (failure != "no key for 3" || log != "a3a4b3") return "failing: $failure $log"

    if (ids(mixedKinds(4)) != "6135204") return "mixed: ${ids(mixedKinds(4))}"
    if (ids(order(arrayOf({ it.name }, { -it.free }))) != "1643250") return "parameter: ${ids(order(arrayOf({ it.name }, { -it.free })))}"
    if (perRound() != "6431520 6520431 6520314 ") return "rounds: ${perRound()}"
    return "OK"
}
