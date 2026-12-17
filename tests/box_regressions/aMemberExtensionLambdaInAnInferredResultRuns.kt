fun <T, R> scoped(receiver: T, block: T.() -> R): R = receiver.block()

var sink = 0L

class Meter(val base: Long) {
    fun record() = scoped(1) { tally { 7L } }
    fun recordQualified() = 2.tally { 5L }
    fun total() = scoped(3) { measure { 4L } }
    fun Int.tally(selector: () -> Long) { sink += base + this + selector() }
    fun Int.measure(selector: () -> Long): Long = base + this + selector()
}

fun box(): String {
    val meter = Meter(10L)
    meter.record()
    meter.recordQualified()
    if (sink != 35L) return "tally"
    return if (meter.total() == 17L) "OK" else "measure"
}
