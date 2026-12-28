// kotlinc keeps a suspend inline function's marked body for the callers that inline it. In that
// body an operand pushed below an invoke of an inline lambda is saved top-first as the invoke is
// reached, the invoke's result stays the `Object` it returns, and a scalar result is unboxed once
// the saved operands are loaded back.
fun three(a: Int, b: Int, c: Int) = a + b + c

class Cell(var v: Int)
class Triple3(val a: Int, val b: Int, val c: Int)

suspend inline fun second(n: Int, crossinline op: suspend (Int) -> Int): Int = n + op(n)
suspend inline fun third(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Int = three(a, b, op(a))
suspend inline fun middle(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Int = three(a, op(b), b)
suspend inline fun longs(a: Long, b: Long, crossinline op: suspend (Long) -> Long): Long = a * op(b) + b
suspend inline fun arrayStore(arr: IntArray, i: Int, crossinline op: suspend (Int) -> Int) { arr[i] = op(i) }
suspend inline fun arrayIndex(arr: IntArray, i: Int, crossinline op: suspend (Int) -> Int): Int = arr[op(i)]
suspend inline fun fieldStore(cell: Cell, i: Int, crossinline op: suspend (Int) -> Int) { cell.v = op(i) }
suspend inline fun construct(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Triple3 = Triple3(a, op(b), b)

fun box(): String = "OK"
