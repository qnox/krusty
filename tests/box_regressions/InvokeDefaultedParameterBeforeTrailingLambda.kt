// A call written through `operator fun invoke` whose declaration has defaulted parameters before the
// trailing lambda must map the lambda to the last parameter while the caller's return type is still
// being inferred from the call.
class Builder private constructor(val label: String) {
    val log = StringBuilder()

    fun add(text: String) {
        log.append(text)
    }

    companion object {
        operator fun invoke(label: String? = null, block: Builder.() -> Unit = {}): String {
            val builder = Builder(label ?: "default")
            builder.block()
            return builder.label + ":" + builder.log
        }
    }
}

class Value {
    operator fun invoke(prefix: String = "p", block: () -> String = { "d" }): String = prefix + block()
}

class Overloaded {
    operator fun invoke(block: () -> String): String = "a" + block()
    operator fun invoke(n: Int = 0, block: () -> String): String = "b$n" + block()
}

val value = Value()
val overloaded = Overloaded()

fun viaCompanion() = Builder { add("O") }
fun viaCompanionNamed() = Builder("n") { add("K") }
fun viaValue() = value { "!" }
fun viaValueDefaults() = value()
fun viaOverloaded() = overloaded { "x" }
fun viaParenthesizedOverloaded() = (Overloaded()) { "OK" }

fun box(): String {
    if (viaCompanion() != "default:O") return "FAIL companion: " + viaCompanion()
    if (viaCompanionNamed() != "n:K") return "FAIL named: " + viaCompanionNamed()
    if (viaValue() != "p!") return "FAIL value: " + viaValue()
    if (viaValueDefaults() != "pd") return "FAIL defaults: " + viaValueDefaults()
    if (viaOverloaded() != "ax") return "FAIL overloaded: " + viaOverloaded()
    if (viaParenthesizedOverloaded() != "aOK") return "FAIL parenthesized: " + viaParenthesizedOverloaded()
    return "OK"
}
