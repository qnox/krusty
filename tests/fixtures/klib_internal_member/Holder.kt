package fixture

class Holder(private val base: Int) {
    internal fun step(): Int = base + 1

    internal fun scaled(by: Int): Int = step() * by

    private fun hidden(): Int = base * 2

    fun next(): Int = scaled(2) + hidden()
}

class Other(private val holder: Holder) {
    fun read(): Int = holder.next()
}
