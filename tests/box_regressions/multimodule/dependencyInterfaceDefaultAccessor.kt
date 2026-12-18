// MODULE: lib
// FILE: Producer.kt
package fixture.accessorcall

// Serialized calls to interface default property accessors dispatch virtually to overrides or
// defaults (including delegated accessors, interface-typed parameters, and qualified super calls).
interface Base<T> {
    val value: T? get() = noValue<T>()
}

fun <T> noValue(): T? = null

interface Derived<T> : Base<T>

class Default<T> : Derived<T>

class Override<T>(override val value: T) : Derived<T>

open class Forward<T>(private val delegate: Derived<T>) : Derived<T> by delegate

class SuperReader : Base<String> {
    override val value: String get() = "overridden"
    fun read(): String? = super<Base>.value
}

fun inheritedDefault(): String? = Forward(Default<String>()).value

fun delegatedOverride(): String? = Forward(Override("OK")).value

fun qualifiedDefault(): String? = SuperReader().read()

interface Descriptor {
    val isNullable: Boolean get() = false
    val name: String
}

class Plain : Descriptor {
    override val name: String = "plain"
}

class Nullable : Descriptor {
    override val name: String = "nullable"
    override val isNullable: Boolean = true
}

fun describe(descriptor: Descriptor): String =
    descriptor.name + if (descriptor.isNullable) "?" else ""

// MODULE: main(lib)
// FILE: Main.kt
import fixture.accessorcall.*

// A consumer class that overrides the library default with an explicit accessor forwarding to a
// delegate, and one that only inherits it.
class Forwarding<T>(private val delegate: Derived<T>) : Derived<T> {
    override val value: T? get() = delegate.value
}

class Inheriting<T> : Derived<T>

fun box(): String {
    val inherited = inheritedDefault()
    if (inherited != null) return "fail inherited: $inherited"
    val qualified = qualifiedDefault()
    if (qualified != null) return "fail qualified: $qualified"
    val delegated = delegatedOverride()
    if (delegated != "OK") return "fail delegated: $delegated"
    val plain = describe(Plain())
    if (plain != "plain") return "fail plain: $plain"
    val nullable = describe(Nullable())
    if (nullable != "nullable?") return "fail nullable: $nullable"
    val forwardedDefault = Forwarding(Default<String>()).value
    if (forwardedDefault != null) return "fail forwarded default: $forwardedDefault"
    val forwardedOverride = Forwarding(Override("OK")).value
    if (forwardedOverride != "OK") return "fail forwarded override: $forwardedOverride"
    val inheriting: Derived<String> = Inheriting()
    if (inheriting.value != null) return "fail inheriting: ${inheriting.value}"
    return "OK"
}
