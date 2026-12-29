// A lambda converted to a functional interface is the only object its file makes. The interface
// inherits a default that overrides a generic member at a type carried another way (`Int` for `T`),
// so the object's table needs a bridge that no class of the file asks for.

// FILE: declarations.kt
interface Named<T> {
    fun name(x: T): String
    fun first(): T
    var last: T
}

fun <T> nameOf(named: Named<T>, x: T): String {
    named.last = x
    return named.name(x) + named.first() + named.last
}

// FILE: overrides.kt
var stored = 0

interface IntNamed : Named<Int> {
    override fun name(x: Int): String = "named " + (x + 1) + " "
    override fun first(): Int = 7
    override var last: Int
        get() = 8
        set(value) {
            stored += value
        }
}

fun interface IntNamedStep : IntNamed {
    fun go(): Int
}

// FILE: main.kt
interface Tagged<T> {
    fun tag(x: T): T
}

interface IntTagged : Tagged<Int> {
    override fun tag(x: Int): Int = x + 1
}

fun interface TaggedStep : IntTagged {
    fun go(): Int
}

fun <T> tagOf(tagged: Tagged<T>, x: T): T = tagged.tag(x)

fun box(): String {
    val step = IntNamedStep { 5 }
    val named = nameOf(step, 1)
    if (named != "named 2 78") return "named: $named"
    if (stored != 1) return "stored: $stored"
    if (step.go() != 5) return "go"
    val offset = named.length
    val capturing = IntNamedStep { offset }
    if (nameOf(capturing, 2) != "named 3 78") return "capturing"
    if (capturing.go() != 10) return "capturing go: ${capturing.go()}"
    if (stored != 3) return "stored twice: $stored"
    val tagged = TaggedStep { 6 }
    if (tagOf(tagged, 1) != 2) return "tag"
    if (tagged.go() != 6) return "tagged go"
    return "OK"
}
