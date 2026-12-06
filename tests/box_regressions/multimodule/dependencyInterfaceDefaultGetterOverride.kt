// A class overrides the default property getter of an interface another module declares, and a read
// through the interface type reaches the override; an implementer that keeps the default reads it.
// MODULE: api
// FILE: Described.kt
package fixture.api

interface Described {
    val label: String get() = "default"
    fun name(): String = "default"
}

// MODULE: main(api)
// FILE: main.kt
import fixture.api.Described

class Renamed : Described {
    override val label: String get() = "renamed"
    override fun name(): String = "renamed"
}

class Plain : Described

fun box(): String {
    val renamed: Described = Renamed()
    if (renamed.name() != "renamed") return "fun " + renamed.name()
    if (renamed.label != "renamed") return "prop " + renamed.label
    val plain: Described = Plain()
    if (plain.name() != "default") return "plain fun " + plain.name()
    if (plain.label != "default") return "plain prop " + plain.label
    return "OK"
}
