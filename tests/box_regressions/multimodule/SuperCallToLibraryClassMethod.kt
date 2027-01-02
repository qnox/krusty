// A program class overrides methods of an open library class and calls the library's
// implementation through `super`: one method the class declares, one it implements from an
// interface, and one with a result and an argument.
// MODULE: lib
interface Closer {
    fun close()
}

open class Plain {
    open fun log(): String = "plain;"
    open fun twice(value: Int): Int = value * 2
}

open class Impl : Closer {
    override fun close() {
        trail += "impl;"
    }
}

var trail = ""

fun trailText(): String = trail

// MODULE: main(lib)
class Derived : Plain() {
    override fun log(): String = super.log() + "derived;"
    override fun twice(value: Int): Int = super.twice(value) + 1
}

class Closing : Impl() {
    override fun close() {
        super.close()
        trail += "closing"
    }
}

fun box(): String {
    val derived = Derived()
    if (derived.log() != "plain;derived;") return "log: ${derived.log()}"
    if (derived.twice(5) != 11) return "twice: ${derived.twice(5)}"
    val closing: Closer = Closing()
    closing.close()
    if (trailText() != "impl;closing") return "close: ${trailText()}"
    return "OK"
}
