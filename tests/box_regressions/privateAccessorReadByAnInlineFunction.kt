// WITH_STDLIB
// A private property with a declared accessor, read or written by an inline function other classes
// copy, is reached through `access$<name>`.
class Reader(private var raw: Long) {
    private val byteCount: Long
        get() = raw + 1
    private var limit: Long
        get() = raw
        set(value) { raw = value }

    internal inline fun <T> read(block: (Long) -> T): T {
        limit = byteCount
        val result = block(limit)
        if (byteCount < limit) throw IllegalStateException()
        return result
    }
    fun own(): Long = byteCount + read { it }
}
class Adapter {
    fun fromDer(r: Reader): Long = r.read { it }
}
fun box(): String = if (Adapter().fromDer(Reader(1)) == 2L && Reader(1).own() == 4L) "OK" else "fail"
