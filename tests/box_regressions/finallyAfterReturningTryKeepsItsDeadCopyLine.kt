// kotlinc writes a `finally` after a `try` body or catch body that cannot complete too, as dead code its
// optimizer removes. The copy's last line stays in effect, so the catch-all handler marks no line
// of its own when its copy opens on that same line; the line number kotlinc keeps for the dead
// copy loses its label and is written at offset 0, in its place in the table. A copy ending on a
// different line leaves the handler's own mark in place. kotlinc's constant-condition pass, which
// runs on a method with an `int` jump and an `int` constant, deletes that dead code, line and all.
class Counter {
    var count = 0
    fun bump(): Int = ++count
    fun touch() { count++ }
}

class Holder(val counter: Counter?, val plain: Counter)

fun safeCall(holder: Holder): Int {
    try {
        return 1
    } finally {
        holder.counter?.bump()
    }
}

fun safeUnitCall(holder: Holder): Int {
    try {
        return 2
    } finally {
        holder.counter?.touch()
    }
}

fun elvisReturn(holder: Holder): Int {
    try {
        return 3
    } finally {
        holder.counter ?: return 30
    }
}

fun safeThenPlain(holder: Holder): Int {
    try {
        return 5
    } finally {
        holder.counter?.bump(); holder.plain.bump()
    }
}

fun catchThrows(holder: Holder, fail: Boolean): Int {
    try {
        if (fail) throw IllegalStateException()
        return 6
    } catch (e: IllegalStateException) {
        throw IllegalArgumentException(e)
    } finally {
        holder.counter?.bump()
    }
}

fun box(): String {
    val counter = Counter()
    val plain = Counter()
    val holder = Holder(counter, plain)
    val sum = safeCall(holder) + safeUnitCall(holder) + elvisReturn(holder) +
        safeThenPlain(holder) + catchThrows(holder, false) +
        elvisReturn(Holder(null, plain))
    val thrown = try {
        catchThrows(holder, true)
    } catch (e: IllegalArgumentException) {
        60
    }
    if (sum + thrown != 107) return "sum $sum"
    if (counter.count != 5) return "counter ${counter.count}"
    if (plain.count != 1) return "plain ${plain.count}"
    return "OK"
}
