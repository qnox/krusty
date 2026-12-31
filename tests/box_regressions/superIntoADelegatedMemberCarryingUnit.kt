// A `super` call enters what the superclass delegates by its declared signature. A parameter of type
// `Unit`, and a parameter or result of a type parameter bounded by `Unit`, carry the object.

interface Echo {
    fun <T : Unit> same(value: T): T
    fun <T : Unit?> optional(value: T): T
    fun plain(value: Unit): String
    fun nullable(value: Unit?): Unit?
    fun nothing(value: Unit)
    var state: Unit
}

class Source : Echo {
    var calls = ""
    override fun <T : Unit> same(value: T): T = value.also { calls += "s" }
    override fun <T : Unit?> optional(value: T): T = value.also { calls += "o" }
    override fun plain(value: Unit): String = "$value".also { calls += "p" }
    override fun nullable(value: Unit?): Unit? = value.also { calls += "n" }
    override fun nothing(value: Unit) { calls += "v" }
    override var state: Unit
        get() { calls += "g" }
        set(value) { calls += if (value === Unit) "u" else "?" }
}

open class Delegating(echo: Echo) : Echo by echo

class Entering(echo: Echo) : Delegating(echo) {
    override fun <T : Unit> same(value: T): T = super.same(value)
    fun generic(): Any = super.same(Unit)
    fun optionalUnit(): Any? = super.optional(Unit)
    fun optionalNull(): Any? = super.optional(null)
    override fun plain(value: Unit): String = super.plain(value) + "!"
    override fun nullable(value: Unit?): Unit? = super.nullable(value)
    override fun nothing(value: Unit) = super.nothing(value)
    override var state: Unit
        get() = super.state
        set(value) {
            super.state = value
        }
}

fun box(): String {
    val source = Source()
    val entering = Entering(source)
    val results = listOf<Any?>(
        entering.same(Unit),
        entering.generic(),
        entering.optionalUnit(),
        entering.nullable(Unit),
        entering.nothing(Unit),
    )
    if (results.any { it !== Unit }) return "$results"
    if (entering.state != Unit) return "state"
    if (entering.optionalNull() != null || entering.nullable(null) != null) return "not null"
    if (entering.plain(Unit) != "kotlin.Unit!") return entering.plain(Unit)
    entering.state = Unit
    return if (source.calls == "ssonvgonpu") "OK" else source.calls
}
