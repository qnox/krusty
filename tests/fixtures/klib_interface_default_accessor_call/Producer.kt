package fixture.accessorcall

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
