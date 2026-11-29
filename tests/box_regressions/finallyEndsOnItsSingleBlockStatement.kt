// A `finally` whose one statement is itself a block (a safe call, an elvis, an increment, a `when`
// that declares its subject) ends on that statement's line, not on its closing brace: the jump
// that leaves the `try` keeps the statement's line. An indexed increment's statements stand in
// the `finally` block itself, which still ends on its brace.
class Listener {
    var completed = 0
    fun complete() { completed++ }
}

class Holder { var value = 0 }

fun box(): String {
    var listener: Listener? = Listener()
    var count = 0
    val holder = Holder()
    val cells = intArrayOf(0)
    var log = ""
    try {
        log += "a"
    } finally {
        listener?.complete()
    }
    try {
        log += "b"
    } finally {
        listener ?: Unit
    }
    try {
        log += "c"
    } finally {
        count++
    }
    try {
        log += "d"
    } finally {
        ++count
    }
    try {
        log += "e"
    } finally {
        holder.value++
    }
    try {
        log += "f"
    } finally {
        when (val seen = count) {
            2 -> count = seen + 1
        }
    }
    try {
        log += "g"
    } finally {
        cells[0]++
    }
    try {
        log += "h"
    } finally {
        listener = null
    }
    return if (log == "abcdefgh" && count == 3 && holder.value == 1 && cells[0] == 1 && listener == null) "OK" else log
}
