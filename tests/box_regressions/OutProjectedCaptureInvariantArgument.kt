class Token<T : Any>(val value: T)

class Cell<T : Any>(val item: T)

class Descriptor<T : Throwable>(val token: Token<out T>)

val <T : Any> Token<T>.cell: Cell<T> get() = Cell(value)

fun <C> C.same(): C = this

fun box(): String {
    val descriptors: List<Descriptor<*>> = listOf(Descriptor(Token(IllegalStateException("boom"))))
    val cells: MutableList<Cell<out Throwable>> = descriptors.mapTo(mutableListOf()) { it.token.cell }.same()
    return if (cells.single().item.message == "boom") "OK" else "FAIL $cells"
}
