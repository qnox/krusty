interface Context {
    val size: Int
}

object Empty : Context {
    override val size: Int get() = 0
}

class Sized(override val size: Int) : Context

interface Ctx {
    val size: Int
}

object Em : Ctx {
    override val size: Int get() = 0
}

class Sz(override val size: Int) : Ctx {
    fun one(o: Ctx): Ctx = Sz(size + o.size)
    fun pickOne(o: Sz): Int = o.size
    fun pickOne(o: Ctx): Ctx = Sz(size + o.size)
}

operator fun Context.plus(other: Context): Context = Sized(size + other.size)

operator fun Context.plus(others: List<Int>): Context = Sized(size + others.size)

fun join(left: Context, right: Context): Context = left + right

fun join(left: Context, rights: List<Int>): Context = left + rights

operator fun Ctx.plus(o: Ctx): Ctx = Sz(size + o.size)

operator fun Ctx.plus(o: List<Int>): Ctx = this

fun solo(a: Ctx): Ctx = a

fun pick(x: Sz): Int = x.size

fun pick(x: Ctx): Ctx = x

fun <R> app(r: R, f: (R) -> R): R = f(r)

fun <R> app2(r: R, s: Int, f: (R, Sz) -> R): R = f(r, Sz(s))

class Bx(val t: Sz) {
    fun <R> fo(i: R, f: (R, Sz) -> R): R = f(i, t)
}

fun total(contexts: List<Context>): Context = contexts.fold(Empty, Context::plus)

fun joined(contexts: List<Context>): Context = contexts.fold(Empty, ::join)

fun box(): String {
    val contexts = listOf(Sized(2), Sized(3))
    val total = total(contexts).size
    val joined = joined(contexts).size
    val a = app(Sz(3), ::solo).size
    val b = app(Sz(3), Sz(9)::one).size
    val c = app2(Em, 4, Ctx::plus).size
    val d = Bx(Sz(4)).fo(Em, Ctx::plus).size
    val e = app(Sz(3), ::pick).size
    val f = app(Sz(3), Sz(9)::pickOne).size
    return if (total == 5 && joined == 5 && a == 3 && b == 12 && c == 4 && d == 4 && e == 3 && f == 12) {
        "OK"
    } else {
        "Fail: $total $joined $a $b $c $d $e $f"
    }
}
