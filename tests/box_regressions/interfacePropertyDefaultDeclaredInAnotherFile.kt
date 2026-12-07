// An interface declares a property with a default getter in one file; a class of another file
// implements the interface without overriding it, and the property is read through the interface,
// through the class, and through a generic use of the interface. A `var` default writes through
// its setter.

// FILE: a.kt
class Impl : Named<String> {
    override val value: String = "O"
}

class Plain : Named<String>

fun box(): String {
    val named: Named<String> = Impl()
    val plain: Named<String> = Plain()
    if (plain.label != "default-K") return "Fail default: ${plain.label}"
    if (named.label != "default-K") return "Fail inherited: ${named.label}"
    plain.tag = "O"
    named.tag = named.tag + "K"
    if (recorded != "OK") return "Fail setter: $recorded"
    return named.value + describe(plain).substring(8)
}

// FILE: b.kt
interface Named<T> {
    val value: T get() = error("no value")
    val label: String get() = "default-K"
    var tag: String
        get() = recorded
        set(value) {
            recorded = value
        }
}

var recorded: String = ""

fun describe(named: Named<*>): String = named.label
