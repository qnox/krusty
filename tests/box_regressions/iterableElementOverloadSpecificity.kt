class Item(val n: Int) : Iterable<Item> {
override fun iterator(): Iterator<Item> = listOf(this).iterator()
}
fun f(a: List<Item>, b: List<Item>): List<Item> { val c = a - b.toSet(); return c }
fun box(): String {
val x = Item(1)
val y = Item(2)
return if (f(listOf(x, y), listOf(x)).size == 1) "OK" else "fail"
}
