// A value class over `Any` is stored as an `Object`, the type a generic parameter has too. A call
// that omits another argument still passes the box, whichever file declares the function.
// FILE: declarations.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Anything(val value: Any)

open class Base<T> {
    fun last(value: T, count: Int = 0): Any? = value
    open fun open(value: T, count: Int = 0): Any? = value
    fun first(count: Int = 0, value: T): Any? = value
}

interface Face<T> {
    fun inherited(value: T, count: Int = 0): Any? = value
}

class Derived : Base<Anything>(), Face<Anything>

fun <T> last(value: T, count: Int = 0): Any? = value

fun <T> first(count: Int = 0, value: T): Any? = value

fun <T> T.extension(count: Int = 0, other: T): Any? = other

// FILE: main.kt
fun box(): String {
    val a = Anything("a")
    val derived = Derived()
    val base: Base<Anything> = derived
    val face: Face<Anything> = derived
    if (base.last(a) != a) return "last"
    if (base.open(a) != a) return "open"
    if (base.first(value = a) != a) return "first"
    if (derived.last(a) != a) return "derived last"
    if (derived.first(value = a) != a) return "derived first"
    if (face.inherited(a) != a) return "face"
    if (derived.inherited(a) != a) return "derived face"
    if (last(a) != a) return "top-level last"
    if (first(value = a) != a) return "top-level first"
    if (a.extension(other = a) != a) return "extension"
    return "OK"
}
