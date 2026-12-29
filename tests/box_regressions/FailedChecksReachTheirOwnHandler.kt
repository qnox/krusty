// WITH_STDLIB
// JVM_PLATFORM_BEHAVIOR: NullReceiverIsNotChecked, NullCastToNonNullTypeIsClassCast
// A frame's checks for a null receiver and for an index outside its array fail the same way
// wherever they stand in it, so each failure must still reach the handler its own check is under:
// the innermost `try` around it, an outer one, or the caller.
interface Named {
    fun size(): Int
}

class Word(private val text: String) : Named {
    override fun size(): Int = text.length
}

// A holder whose `get` hands back its null as a `T`: the unchecked cast is erased, so only the
// call on the result can fail.
class Holder<T>(private val value: Any?) {
    @Suppress("UNCHECKED_CAST")
    fun get(): T = value as T
}

fun sum(values: IntArray, from: Int, to: Int): Int {
    var total = 0
    for (index in from until to) total += values[index]
    return total
}

// Several checks under no `try`: every failure leaves the frame.
fun unguarded(first: Holder<Named>, second: Holder<Named>, values: IntArray, index: Int): Int {
    val one = first.get()
    val two = second.get()
    return one.size() + values[index] + two.size() + values[index + 1] + one.size()
}

// The same failures under nested handlers, and again after them.
fun guarded(name: Holder<Named>, values: IntArray, index: Int): String {
    val log = StringBuilder()
    try {
        try {
            log.append(values[index])
        } catch (e: IndexOutOfBoundsException) {
            log.append("inner index;")
            log.append(values[index + 100])
        }
        log.append(name.get().size())
        log.append(values[index + 1])
    } catch (e: IndexOutOfBoundsException) {
        log.append("outer index;")
    } catch (e: NullPointerException) {
        log.append("outer null;")
    } finally {
        log.append("finally;")
    }
    try {
        log.append(values[index + 1])
        log.append(name.get().size())
    } catch (e: RuntimeException) {
        log.append(if (e is NullPointerException) "later null" else "later index")
    }
    return log.toString()
}

fun caught(call: () -> Int): String =
    try {
        call().toString()
    } catch (e: NullPointerException) {
        "null"
    } catch (e: IndexOutOfBoundsException) {
        "index"
    }

fun box(): String {
    val three = intArrayOf(1, 2, 3)
    val word = Holder<Named>(Word("four"))
    val none = Holder<Named>(null)

    if (sum(three, 0, 3) != 6) return "sum"
    if (caught { sum(three, 2, 5) } != "index") return "sum past the end"
    if (caught { sum(three, -1, 1) } != "index") return "sum before the start"

    if (caught { unguarded(word, word, three, 1) } != "17") return "unguarded"
    if (caught { unguarded(none, word, three, 1) } != "null") return "unguarded first null"
    if (caught { unguarded(word, none, three, 1) } != "null") return "unguarded second null"
    if (caught { unguarded(word, word, three, 3) } != "index") return "unguarded first index"
    if (caught { unguarded(word, word, three, 2) } != "index") return "unguarded second index"
    if (caught { unguarded(word, none, three, 3) } != "index") return "unguarded index before null"

    val inside = guarded(word, three, 0)
    if (inside != "142finally;24") return "guarded inside: $inside"
    val outside = guarded(word, three, 7)
    if (outside != "inner index;outer index;finally;later index") return "guarded outside: $outside"
    val last = guarded(word, three, 2)
    if (last != "34outer index;finally;later index") return "guarded last: $last"
    val absent = guarded(none, three, 0)
    if (absent != "1outer null;finally;2later null") return "guarded null: $absent"
    return "OK"
}
