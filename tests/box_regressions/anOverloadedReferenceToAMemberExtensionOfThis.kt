// An overloaded callable reference passed to a member extension of an implicit receiver takes its
// expected function type from the selected parameter, so it can pick its overload.

interface Src { fun read(): String; fun read(n: Long): String }

class Impl : Src {
    override fun read() = "OK"
    override fun read(n: Long) = "long"
}

class B {
    fun only() = consume(Src::read)
    fun sized() = consume(Src::read) { it.length }
    fun explicit() = this.consume(Src::read) { it.length }
    private fun <T : Any> B.consume(c: (Src) -> T): T = c(Impl())
    private fun <T : Any> B.consume(c: (Src) -> T, size: (T) -> Int): T {
        val value = c(Impl())
        size(value)
        return value
    }
}

class Concrete {
    fun fixed() = consume(Src::read)
    private fun Concrete.consume(c: (Src) -> String): String = c(Impl())
}

// A local extension is nearer than the member extension and takes the reference's overload.
class Local {
    private fun Local.consume(c: (Src) -> String): String = "member " + c(Impl())
    fun viaLocal(): String {
        fun Local.consume(c: (Src, Long) -> String): String = "local " + c(Impl(), 1L)
        return consume(Src::read)
    }
}

// An override ranks above the member extension it overrides.
open class Base {
    open fun Base.take(c: (Src) -> String): String = "base " + c(Impl())
}

class Derived : Base() {
    override fun Base.take(c: (Src) -> String): String = c(Impl())
    fun overridden() = take(Src::read)
}

// A local declaration the arguments do not fit leaves the call to the next level.
fun top(c: (Int) -> Int, s: String): String = "top$s" + c(1)

class Misfit {
    private fun use(c: (Int, Int) -> Int): String = "own " + c(1, 2)
    private fun Misfit.consume(c: (Src) -> String, n: Int): String = c(Impl()) + n
    fun count(): String {
        fun Misfit.top(c: (Int) -> Int): String = "local " + c(1)
        return top({ it }, "x")
    }
    fun shape(): String {
        fun Misfit.use(c: (Int) -> Int): String = "local " + c(1)
        return use { a, b -> a + b }
    }
    fun reference(): String {
        fun Misfit.consume(c: (Src) -> String): String = "local " + c(Impl())
        return consume(Src::read, 3)
    }
    fun all() = listOf(count(), shape(), reference()).joinToString()
}

// The narrower extension receiver wins between two member extensions of `this`.
fun over(n: Int) = "int$n"
fun over(n: Long) = "long$n"

class Ranked {
    private fun Any.pick(c: (Int) -> String) = "any " + c(1)
    private fun Ranked.pick(c: (Int) -> String) = "own " + c(1)
    fun go() = pick(::over)
}

// Applicability comes before ranking, and before a block is taken to own the name.
class Typed {
    fun Typed.pick(n: Int, c: (Long) -> String) = "C" + c(1)
    fun Any.pick(s: String, c: (Int) -> String) = "A" + c(1)
    fun go() = pick("x", ::over)
}

class Nested {
    fun nested(): String {
        fun Nested.put(c: (Int) -> String) = "outer" + c(1)
        return run {
            fun Nested.put(c: (Int) -> String, n: Int) = "inner" + c(n)
            put(::over)
        }
    }
}

fun box(): String {
    if (Typed().go() != "Aint1") return Typed().go()
    if (Nested().nested() != "outerint1") return Nested().nested()
    if (Ranked().go() != "own int1") return Ranked().go()
    val misfit = Misfit().all()
    if (misfit != "topx1, own 3, OK3") return misfit
    if (Derived().overridden() != "OK") return Derived().overridden()
    if (Local().viaLocal() != "local long") return Local().viaLocal()
    val b = B()
    val all = listOf(b.only(), b.sized(), b.explicit(), Concrete().fixed())
    return if (all.all { it == "OK" }) "OK" else all.toString()
}
