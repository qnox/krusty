// Repository-owned shapes of the mechanism: constructors of the enclosing generic class with no
// expected type (direct, nested, secondary, swapped, inside a lambda, as a generic argument), and
// generic functions calling themselves through an argument and through an implicit receiver.

class Cell<E>(val item: E) {
fun same(next: E): Cell<E> {
val made = Cell(next)
return made
}
fun nested(next: E): Cell<Cell<E>> {
val inner = Cell(next)
val outer = Cell(inner)
return outer
}
fun inLambda(): Cell<E> {
val made = run { Cell(item) }
return made
}
fun asArgument(): List<Cell<E>> {
val both = listOf(Cell(item), this)
return both
}
fun <F> foreign(next: F): Cell<F> {
val made = Cell(next)
return made
}
}
class Couple<A, B>(val first: A, val second: B) {
constructor(first: A, second: B, tag: Int) : this(first, second)
fun copy(): Couple<A, B> {
val made = Couple(first, second, 0)
return made
}
fun swap(): Couple<B, A> {
val made = Couple(second, first)
return made
}
}
fun <V> repeated(value: V, times: Int): List<V> {
if (times == 0) return emptyList()
val rest = repeated(value, times - 1)
return rest + value
}
fun <V> V.chain(times: Int): List<V> {
if (times == 0) return emptyList()
val rest = chain(times - 1)
return rest + this
}
fun box(): String {
val cell = Cell("a")
if (cell.same("b").item != "b") return "same"
if (cell.nested("c").item.item != "c") return "nested"
if (cell.inLambda().item != "a") return "lambda"
if (cell.asArgument().size != 2) return "argument"
if (cell.foreign(7).item != 7) return "foreign"
val couple = Couple(1, "two")
if (couple.copy().second != "two") return "secondary"
if (couple.swap().first != "two") return "swap"
if (repeated("r", 3) != listOf("r", "r", "r")) return "recursive"
if ("x".chain(2) != listOf("x", "x")) return "receiver"
return "OK"
}
