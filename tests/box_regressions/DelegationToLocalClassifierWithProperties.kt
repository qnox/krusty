interface I {
    val p: Int
    var q: String
    val Int.twice: Int
    fun f(): String
}

class Box(val v: Int)

interface G<T> {
    val item: T
}

object TopLiteral : I by (object : I {
    override val p: Int = 1
    override var q: String = "a"
    override val Int.twice: Int get() = this * 2
    override fun f() = "x"
})

class SuperArgument : I by (object : I {
    override val p = 2
    override var q = "b"
    override val Int.twice: Int get() = this * 3
    override fun f() = "y"
})

fun local(): String {
    val delegate = object : I {
        override val p: Int get() = 3
        override var q = "c"
        override val Int.twice: Int get() = this * 4
        override fun f() = "z"
    }
    val wrapped = object : I by delegate {}
    wrapped.q = wrapped.q + "!"
    return "" + wrapped.p + wrapped.q + wrapped.read() + wrapped.f()
}

fun localClass(): String {
    class L(override val p: Int) : I {
        override var q = "d"
        override val Int.twice: Int get() = this * 5
        override fun f() = "w"
    }
    class Holder(seed: Int) : I by L(seed)
    val anonymous = object : I by L(4) {}
    val h = Holder(5)
    return "" + anonymous.p + h.p + h.q + h.read() + h.f()
}

fun <T> generic(value: T): T {
    class Holder<R>(override val item: R) : G<R>
    val g = object : G<T> by Holder(value) {}
    return g.item
}

fun box(): String {
    val a = "" + TopLiteral.p + TopLiteral.q + TopLiteral.read() + TopLiteral.f()
    val s = SuperArgument()
    val b = "" + s.p + s.q + s.read() + s.f()
    val result = a + "/" + b + "/" + local() + "/" + localClass() + "/" + generic("g")
    return if (result == "1a2x/2b3y/3c!4z/45d5w/g") "OK" else result
}

fun I.read(): Int = 1.twice
