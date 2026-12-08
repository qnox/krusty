data class Target(val name: String) {
    companion object {
        fun parse(source: String): Target = Target(source)
    }
}

private val parser = Target::parse
private fun safe(input: String?) = input?.let(Target::parse)?.name
private fun plain(input: String) = input.let(Target::parse).name
private fun explicitCompanion(input: String?) = input?.let(Target.Companion::parse)?.name
private fun fixedResult(input: String): Target = input.let(Target::parse)
private fun fixedArguments(input: String) = input.let<String, Target>(Target::parse)

open class Owner {
    open fun describe(): String = "outer"
    companion object : Owner() {
        override fun describe(): String = "companion"
    }
}

private val unbound = Owner::describe
private val bound: () -> String = Owner::describe

fun box(): String {
    if (parser("OK").name != "OK" || plain("OK") != "OK") return "inferred reference"
    if (safe("OK") != "OK" || safe(null) != null) return "safe call"
    if (explicitCompanion("OK") != "OK" || fixedResult("OK").name != "OK") return "typed reference"
    if (fixedArguments("OK").name != "OK") return "type arguments"
    return if (unbound(Owner()) == "outer" && bound() == "companion") "OK" else "receiver selection"
}
