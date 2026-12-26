class Handle : AutoCloseable {
    override fun close() {}
}
fun two(): Int = 2

fun fetch(): Int {
    return Handle().use {
        val first = two()
        first + two()
    }
}

fun fetch2(): Int {
    Handle().use {
        val first = two()
        return first + two()
    }
}

fun box(): String = if (fetch() == 4 && fetch2() == 4) "OK" else "FAIL"
