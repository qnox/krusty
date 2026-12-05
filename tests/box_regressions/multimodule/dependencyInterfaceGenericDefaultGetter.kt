// A class applies a generic library interface at a type and keeps the interface's default property
// getter, which reads the class type parameter. A read through the interface type reaches the
// default, at the applied type, as does one through the class.
// MODULE: api
// FILE: Cell.kt
package fixture.api

interface Cell<T> {
    val value: T? get() = null
    val label: String get() = "cell"
}

// MODULE: main(api)
// FILE: main.kt
import fixture.api.Cell

class Empty : Cell<String>

class Named : Cell<String> {
    override val value: String? get() = "named"
}

fun box(): String {
    val empty: Cell<String> = Empty()
    if (empty.value != null) return "empty value " + empty.value
    if (empty.label != "cell") return "empty label " + empty.label
    val named: Cell<String> = Named()
    if (named.value != "named") return "named value " + named.value
    if (Empty().value != null) return "class empty"
    return "OK"
}
