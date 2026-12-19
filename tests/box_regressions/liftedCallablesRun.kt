fun measure(): Int {
    fun scale(): Int {
        fun unit() = 3
        return unit()
    }
    val first = { 4 }
    run {
        fun inner() = 5
        inner()
    }
    if (first() > 0) {
        fun pick() = 1
        pick()
    }
    if (first() > 0) {
        fun pick() = 2
        pick()
    }
    val last = { 6 }
    return scale() + first() + last()
}
fun measure(label: String): Int {
    val size = { label.length }
    if (size() > 0) {
        fun pick() = 3
        pick()
    }
    return size()
}
class Gauge(val base: Int) {
    val offset: () -> Int = { 10 }
    init {
        val probe = { 1 }
        probe()
    }
    constructor(text: String) : this(text.length) {
        val probe = { 2 }
        probe()
    }
    val reading: Int
        get() {
            fun twice(x: Int) = x * 2
            return twice(base)
        }
    fun read(): Int {
        fun pick() = base
        return pick()
    }
}
val total by lazy { 7 }
fun holder(): Int {
    class Local {
        fun value(): Int {
            val v = { 8 }
            return v()
        }
    }
    val anon = object {
        fun value(): Int {
            val v = { 9 }
            return v()
        }
    }
    return Local().value() + anon.value()
}
class Deferred {
    fun values(): Int {
        val later: suspend () -> Int = { 1 }
        val now = { 2 }
        return now()
    }
}
fun box(): String {
    val sum = measure() + measure("ab") + Gauge("abc").offset() + Gauge(1).reading +
        Gauge(2).read() + total + holder() + Deferred().values()
    return if (sum == 55) "OK" else "fail: $sum"
}
