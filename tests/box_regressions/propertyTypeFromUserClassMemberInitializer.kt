
class Box(val i: Int)

class Cursor(val from: Box) {
    var c = from.i
    fun value(): Int = c
}

fun box(): String {
    val cur = Cursor(Box(7))
    return if (cur.value() == 7) "OK" else "FAIL"
}
