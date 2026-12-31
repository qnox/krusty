// An extension property declared in an interface is read and written in another file than the
// interface's: the access dispatches to the implementation of the object at hand.

// FILE: declarations.kt
interface Scale {
    val Int.scaled: Int
    var StringBuilder.label: String
    val String.shout: String get() = uppercase() + "!"
}

interface Holder<T> {
    val T.described: String
}

// FILE: implementations.kt
class Twice : Scale {
    override val Int.scaled: Int get() = this * 2
    override var StringBuilder.label: String
        get() = toString()
        set(value) {
            append(value)
        }
}

class Thrice : Scale {
    override val Int.scaled: Int get() = this * 3
    override var StringBuilder.label: String
        get() = "<$this>"
        set(value) {
            append(value).append(value)
        }
    override val String.shout: String get() = this + "?"
}

class Texts : Holder<String> {
    override val String.described: String get() = "text $this"
}

// FILE: main.kt
fun use(scale: Scale): String = with(scale) {
    val text = StringBuilder()
    text.label = "a"
    text.label += "b"
    "${5.scaled} ${text.label} ${"x".shout}"
}

fun <T> describe(holder: Holder<T>, value: T): String = with(holder) { value.described }

fun box(): String {
    val twice = use(Twice())
    if (twice != "10 aab X!") return "twice: $twice"
    val thrice = use(Thrice())
    if (thrice != "15 <aa<aa>b<aa>b> x?") return "thrice: $thrice"
    val described = describe(Texts(), "y")
    if (described != "text y") return "described: $described"
    return "OK"
}
