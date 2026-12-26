// WITH_STDLIB
// A value class constructor runs its `init` block on the value it constructs: a side effect that
// reads `this` through a member, an `init` that throws, a class with a secondary constructor, a
// construction in a loop and one boxed into `Any`.
var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Bounded(val raw: Int) {
    init {
        log += "b$raw;"
        if (isNegative()) throw IllegalStateException("negative $raw")
    }

    fun isNegative() = raw < 0
    fun plus(other: Int) = Bounded(raw + other)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Named(val raw: Int) {
    constructor(text: String) : this(text.length)

    init {
        log += "n$raw;"
    }
}

// Counted in an object of its own: a target may initialize a companion lazily or when the file
// starts, so only the number of runs is pinned, not when they happen.
object CompanionRuns {
    var count = 0
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tagged(val raw: Int) {
    constructor(text: String) : this(text.length)

    companion object {
        init {
            CompanionRuns.count++
        }
    }
}

fun <T> identity(value: T): T = value

fun box(): String {
    log = ""
    val three = Bounded(1).plus(2)
    if (three.raw != 3 || log != "b1;b3;") return "init order: ${three.raw} $log"

    log = ""
    try {
        Bounded(2).plus(-5)
        return "no exception"
    } catch (e: IllegalStateException) {
        if (e.message != "negative -3" || log != "b2;b-3;") return "thrown: ${e.message} $log"
    }

    log = ""
    var sum = 0
    for (i in 0 until 4) sum += Bounded(i).raw
    if (sum != 6 || log != "b0;b1;b2;b3;") return "loop: $sum $log"

    log = ""
    val boxed: Any = Bounded(7)
    if ((boxed as Bounded).raw != 7 || log != "b7;") return "boxed: $log"
    if (identity(Bounded(8)).raw != 8) return "generic"

    log = ""
    if (Named("four").raw != 4 || Named(5).raw != 5 || log != "n4;n5;") return "secondary: $log"

    if (Tagged(6).raw != 6 || Tagged(7).raw != 7 || CompanionRuns.count != 1) return "companion: ${CompanionRuns.count}"
    return "OK"
}
