class Crate(vararg val slots: Int) {
constructor(label: String, vararg extra: String) : this(label.length)
fun pick(vararg picks: Int): Int = picks[0]
fun pickThen(vararg picks: Int, tail: Int): Int = picks[0] + tail
fun Crate.nested(vararg picks: Int): Int = picks[0]
}
enum class Tier(vararg val marks: Int) { LOW(1), HIGH(2, 3) }
class Shelf(vararg val rows: Int, val depth: Int = 1)
fun first(vararg values: Int): Int = values[0]
fun Crate.stacked(vararg values: Int): Int = values[0]
fun defaulted(vararg values: Int, bias: Int = 2): Int = values[0] + bias
fun leading(bias: Int = 2, vararg values: Int): Int = values[0] + bias
suspend fun waiting(vararg values: Int): Int = values[0]
fun box(): String {
val base = 3
fun offset(vararg values: Int): Int = values[0] + base
val total = Crate(1).pick(1) + first(1) + defaulted(1) + leading(4, 1) + offset(1)
return if (total == 14) "OK" else "fail: " + total
}
