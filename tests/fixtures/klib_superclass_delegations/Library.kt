package fixture

open class Base(val value: Int)

// An object literal and a local class whose superclass delegations each name a library
// constructor. Each links that constructor in its delegation role, never as an allocation.
fun objectValue(): Int = object : Base(2) {}.value

fun localValue(): Int {
    class Local : Base(3)
    return Local().value
}
