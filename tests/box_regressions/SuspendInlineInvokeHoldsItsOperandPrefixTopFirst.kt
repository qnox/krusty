// kotlinc keeps a suspend inline function's marked body for the callers that inline it. In that
// body an operand pushed below an invoke of an inline lambda is saved top-first as the invoke is
// reached, the invoke's result stays the `Object` it returns, and a scalar result is unboxed once
// the saved operands are loaded back.
fun three(a: Int, b: Int, c: Int) = a + b + c

class Cell(var v: Int)
inline class Wrapped(val x: Int)
fun mix(a: Long, b: String, c: Wrapped) = "$a$b${c.x}"
class Triple3(val a: Int, val b: Int, val c: Int)
class P { var u: UInt = 0u; var b: UByte = 1u }

suspend inline fun second(n: Int, crossinline op: suspend (Int) -> Int): Int = n + op(n)
suspend inline fun third(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Int = three(a, b, op(a))
suspend inline fun middle(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Int = three(a, op(b), b)
suspend inline fun longs(a: Long, b: Long, crossinline op: suspend (Long) -> Long): Long = a * op(b) + b
suspend inline fun arrayStore(arr: IntArray, i: Int, crossinline op: suspend (Int) -> Int) { arr[i] = op(i) }
suspend inline fun arrayIndex(arr: IntArray, i: Int, crossinline op: suspend (Int) -> Int): Int = arr[op(i)]
suspend inline fun fieldStore(cell: Cell, i: Int, crossinline op: suspend (Int) -> Int) { cell.v = op(i) }
suspend inline fun construct(a: Int, b: Int, crossinline op: suspend (Int) -> Int): Triple3 = Triple3(a, op(b), b)
suspend inline fun fieldPlus(cell: Cell, i: Int, crossinline op: suspend (Int) -> Int) { cell.v += op(i) }
suspend inline fun template(a: Int, s: String, crossinline op: suspend (Int) -> Int): String = "x$a-${op(a)}-$s"
suspend inline fun mixed(a: Long, s: String, crossinline op: suspend (String) -> String, crossinline w: suspend (Int) -> Wrapped): String = mix(a, op(s), w(3))
suspend inline fun unitAfterInt(a: Int, crossinline op: suspend (Int) -> Int, crossinline u: suspend (Int) -> Unit): Int { val r = a + op(a); u(a); return r }
suspend inline fun intAfterUnit(a: Int, crossinline u: suspend (Int) -> Unit, crossinline op: suspend (Int) -> Int): Int { u(a); return op(a) }
suspend inline fun unitAfterUnit(a: Int, crossinline p: suspend (Int) -> Unit, crossinline q: suspend (Int) -> Unit) { p(a); q(a) }
suspend inline fun w3(p: P, crossinline op: suspend () -> UInt) { p.u = op() }
suspend inline fun w5(p: P, crossinline op: suspend () -> UByte) { p.b = op() }

fun box(): String = "OK"
