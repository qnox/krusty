// A lambda or local function that reads an object's captures takes them in the order its body
// reads them, whether it reads a value or writes a captured variable. A delegated local's delegate
// comes after those, as a capture of its accessor.

class Delegate(var value: String) {
    operator fun getValue(thisRef: Any?, kProperty: Any?) = value
    operator fun setValue(thisRef: Any?, kProperty: Any?, newValue: String) {
        value = newValue
    }
}

fun sink(block: () -> Unit) = block()

class Outer(val q: Int) {
    fun method(p: Int): Int {
        var seen = 0
        object {
            fun run() = sink { seen = q + p }
        }.run()
        return seen
    }

    fun nested(p: Int): Int {
        var seen = 0
        object {
            fun run() = sink { sink { seen = p + q } }
        }.run()
        return seen
    }

    fun localFunction(p: Int): Int {
        val o = object {
            fun run(): Int {
                fun add(): Int = q + p
                return add()
            }
        }
        return o.run()
    }
}

fun initializer(p: Int): Int {
    var seen = 0
    object {
        init {
            sink { seen = p }
        }
    }
    return seen
}

fun compound(p: Int): Int {
    var seen = 0
    object {
        fun run() {
            sink { seen += p }
        }
    }.run()
    return seen
}

fun delegatedRead(p: String): String {
    val x by Delegate("O")
    val read = { x + p }
    return read()
}

fun delegatedWrite(p: String): String {
    var x by Delegate("O")
    var seen = ""
    val write = {
        x = p
        seen = x
    }
    write()
    return seen
}

fun delegatedFromStorage(): String {
    val x by Delegate("O")

    class Local(val y: String) {
        val read = { x + y }
    }

    return Local("K").read()
}

fun box(): String {
    if (delegatedRead("K") != "OK") return "delegated read"
    if (delegatedWrite("OK") != "OK") return "delegated write"
    if (delegatedFromStorage() != "OK") return "delegated from storage"
    val outer = Outer(1)
    if (outer.method(2) != 3) return "method"
    if (outer.nested(2) != 3) return "nested"
    if (outer.localFunction(2) != 3) return "local function"
    if (initializer(2) != 2) return "initializer"
    return if (compound(2) == 2) "OK" else "compound"
}
