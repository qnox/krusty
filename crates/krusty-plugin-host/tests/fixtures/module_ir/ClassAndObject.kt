package classobject

interface Greeter {
    fun greet(): String {
        return "hi"
    }
}

open class Counter {
    fun base(): String = "ten"

    fun compute(x: String): String {
        val b = this.base()
        return "$b:$x"
    }

    protected fun hidden(x: String): String = "${base()}:$x"
}

object MathBox {
    fun tag(x: String): String = "[$x]"

    fun calc(x: String): String = tag(x)
}

fun callClass(c: Counter, x: String): String = c.compute(x)

fun runObject(x: String): String = MathBox.calc(x)
