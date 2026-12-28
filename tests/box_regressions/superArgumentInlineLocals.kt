// Inline code in superclass constructor arguments keeps its debug locals in the constructor,
// with and without initializer statements after the call.
open class Base(val s: String)

class Block : Base(run { val q = "a"; q })

class Receiver : Base("b".run { this })

class Initialized : Base(run { val q = "c"; q }) {
    val tail = s + "!"
}

enum class Entry(val x: String) {
    First(run { "d" }),
    Second("e".run { this }) {
        val closure = { x }
    }
}

class Delegated(val n: String) {
    constructor() : this(run { val q = "f"; q })
}

fun box(): String {
    val results = Block().s + Receiver().s + Initialized().tail + Entry.First.x + Entry.Second.x +
        Delegated().n
    return if (results == "abc!def") "OK" else "fail: $results"
}
