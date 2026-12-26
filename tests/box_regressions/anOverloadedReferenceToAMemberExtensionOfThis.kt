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

fun box(): String {
    if (Local().viaLocal() != "local long") return Local().viaLocal()
    val b = B()
    val all = listOf(b.only(), b.sized(), b.explicit(), Concrete().fixed())
    return if (all.all { it == "OK" }) "OK" else all.toString()
}
