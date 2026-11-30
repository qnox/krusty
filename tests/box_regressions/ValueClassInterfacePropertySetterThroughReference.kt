// WITH_STDLIB
import kotlin.reflect.KMutableProperty1

interface Counter {
    var count: Int
}

var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tally(val start: Int) : Counter {
    override var count: Int
        get() = start
        set(value) {
            log += "$start->$value;"
        }
}

fun box(): String {
    val reference: KMutableProperty1<Tally, Int> = Tally::count
    val tally = Tally(7)
    reference.set(tally, 9)
    if (reference.get(tally) != 7) return "get ${reference.get(tally)}"
    val counter: Counter = Tally(3)
    counter.count = 4
    if (counter.count != 3) return "interface get ${counter.count}"
    if (log != "7->9;3->4;") return "log $log"
    return "OK"
}
