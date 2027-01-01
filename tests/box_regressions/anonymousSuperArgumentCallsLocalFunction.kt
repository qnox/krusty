// A superclass argument of an anonymous object is evaluated where the object is constructed, so a
// local function it calls does not make the object capture what the function captures.
open class Base(val first: String, val second: String)

fun box(): String {
    var log = ""
    fun edge(value: String): String {
        log += value
        return value
    }
    val copy = object : Base(edge("A"), edge("B")) {}
    if (log != "AB" || copy.first != "A" || copy.second != "B") return "order: $log"
    val reading = object : Base(edge("C"), log) {
        fun seen(): String = log + first + second
    }
    return if (reading.seen() == "ABCCABC") "OK" else reading.seen()
}
