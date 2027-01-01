// WITH_STDLIB
// In a method with a coroutine machine, an operand held below a `try` comes back at the start of
// the `finally` catch-all handler, before the finalizer copy, as it does in a typed catch.
import kotlin.coroutines.*

class Cell(var v: Int)
class Pending(val resumed: ArrayList<Continuation<Int>>, val finalized: Cell)

suspend fun later(p: Pending, x: Int): Int = suspendCoroutine { p.resumed.add(it) }

fun finish(p: Pending) { p.finalized.v++ }

suspend fun plusTry(p: Pending, x: Int): Int = x + try { later(p, 1) } finally { finish(p) }
suspend fun storeTry(p: Pending, c: Cell) { c.v = try { later(p, 1) } finally { finish(p) } }
suspend fun plusPlainTry(p: Pending, x: Int): Int { val y = later(p, x); return y + try { x } finally { finish(p) } }
suspend fun plusTryCatch(p: Pending, x: Int): Int = x + try { later(p, 1) } catch (e: Exception) { 2 } finally { finish(p) }
suspend fun capturedStore(p: Pending): Int {
    var t = 0
    val step: suspend () -> Unit = { t = try { later(p, 1) } finally { finish(p) } }
    step()
    return t
}

fun box(): String {
    var result = "not run"
    val cell = Cell(0)
    val pending = Pending(ArrayList(), Cell(0))
    val body: suspend () -> Unit = {
        val a = plusTry(pending, 10)
        storeTry(pending, cell)
        val b = plusPlainTry(pending, 5)
        val c = plusTryCatch(pending, 20)
        val d = capturedStore(pending)
        result = if (a == 17 && cell.v == 8 && b == 10 && c == 29 && d == 4 && pending.finalized.v == 5) "OK" else "$a ${cell.v} $b $c $d ${pending.finalized.v}"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    for (value in listOf(7, 8, 5, 9, 4)) pending.resumed.removeAt(0).resume(value)
    return result
}
