class Cell<T>(val v: T)
interface Ordered<V>
class Rank(val n: Int) : Ordered<Rank>
class Gen<A>(val a: A) {
fun read(): A {
fun get(): A = a
return get()
}
}
fun <T, S> outer(t: T, s: S): Int {
fun <U> mixed(a: U, b: T): Int = 1
fun bodyOnly(): Int { val c: Cell<S>? = null; return if (c == null) 1 else 2 }
fun <V : Ordered<V>> bounded(v: V): Int = 1
fun <U> nest(u: U): Int {
fun <W> inner(w: W, t2: T, u2: U): Int = 1
return inner(1, t, u)
}
fun retFirst(x: T): Cell<S>? = null
fun caller(): Int = bodyOnly()
fun T.ext(y: S): Int = 1
val literal = { c: Cell<T> -> 1 }
val anonymous = fun(c: Cell<T>): Int = 1
val plain = fun(c: Cell<String>): Int = 1
return mixed(1, t) + bodyOnly() + bounded(Rank(1)) + nest(2) +
(if (retFirst(t) == null) 1 else 0) + caller() + t.ext(s) +
literal(Cell(t)) + anonymous(Cell(t)) + plain(Cell(""))
}
fun box(): String = if (outer(1, "x") == 10) Gen("OK").read() else "fail"
