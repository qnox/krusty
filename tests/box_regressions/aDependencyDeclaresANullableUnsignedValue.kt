// MODULE: lib
// FILE: lib.kt
class Content(val ended: ULong?, val ui: UInt?, val ub: UByte?, val us: UShort?) {
    fun get(): ULong? = null
    fun take(x: ULong?, y: UInt = 2u): String = "$x$y"
    var mutable: ULong? = null
    fun arr(): Array<ULong> = arrayOf(1u)
}
class Holder(val x: ULong? = null)
var top: ULong? = 3u
fun topTake(x: UInt?): String = "$x"

// MODULE: main(lib)
// FILE: main.kt
fun box(): String {
    val c = Content(1u, null, 2u, null)
    if (!(c.ended != null)) return "1"
    if (c.ui != null) return "2"
    if (c.ub == null) return "3"
    if (c.us != null) return "4"
    if (c.get() != null) return "5"
    c.mutable = 5u
    if (c.mutable != 5uL) return "6"
    if (c.take(c.ended) != "12") return "7 ${c.take(c.ended)}"
    if (c.take(null, 3u) != "null3") return "8"
    val h = Holder(c.ended)
    if (h.x != 1uL) return "9"
    if (top != 3uL) return "10"
    top = c.mutable
    if (top != 5uL) return "11"
    if (topTake(c.ui) != "null") return "12"
    if (c.arr()[0] != 1uL) return "13"
    return "OK"
}
