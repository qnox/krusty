// kotlinc inlines every call of an inline member, whichever class declares it. A reified member
// cannot run as an ordinary method at all: its emitted body throws, so only a spliced call works
// (`reified/method.kt`, `typeErasure/funWithReifiedTypeParameterInsideClass.kt`).
// FILE: Lib.kt
class Probe(val value: Any?) {
    inline fun <reified T> holds(): Boolean = value is T
    inner class Inner { inline fun <reified T> holds(x: Any?): Boolean = x is T }
}
class Other
// FILE: Main.kt
fun box(): String {
    if (!Probe(Other()).holds<Other>()) return "fail: holds"
    if (Probe(Probe(null)).holds<Other>()) return "fail: rejects"
    if (!Probe(null).Inner().holds<Other?>(null)) return "fail: inner"
    return "OK"
}
