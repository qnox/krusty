class Cell<T>(val value: T)
enum class Level(val base: Int, val step: Int = 7) {
LOW(1) { override fun total(): Int = base + step },
HIGH(2, 3);
open fun total(): Int = base * step
}
enum class Origin(val size: Int) {
NEAR("ab") { override fun span(): Int = size + 1 },
FAR(5);
constructor(text: String) : this(text.length)
open fun span(): Int = size
}
enum class Slot(val cell: Cell<String>) {
FIRST(Cell("O")) { override fun read(): String = cell.value },
SECOND(Cell("K"));
open fun read(): String = cell.value
}
fun box(): String {
val levels = Level.LOW.total() * 10 + Level.HIGH.total()
val origins = Origin.NEAR.span() * 10 + Origin.FAR.span()
val slots = Slot.FIRST.read() + Slot.SECOND.read()
return if (levels == 86 && origins == 35) slots else "fail"
}
