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
private val unboundExpected: (Owner) -> String = Owner::describe
private val bound: () -> String = Owner::describe

class Shadowed {
    fun pick(): String = "outer"
    companion object
}
fun Shadowed.Companion.pick(owner: Shadowed): String = "companionExt"
fun Shadowed.Companion.onlyExt(): String = "companionExt"

private val pickExpected: (Shadowed) -> String = Shadowed::pick
private val companionOnlyExt: () -> String = Shadowed::onlyExt

class FallthroughProp {
    fun item(): String = "outerFn"
    companion object {
        val item: String = "companionProp"
    }
}
private val propViaNonFun: kotlin.reflect.KProperty0<String> = FallthroughProp::item
private val companionPropToOuterFun: (FallthroughProp) -> String = FallthroughProp::item

class SameStep {
    val item: Int = 1
    fun item(): String = "sameStepFn"
}
private val sameStepFn: (SameStep) -> String = SameStep::item

fun box(): String {
    if (parser("OK").name != "OK" || plain("OK") != "OK") return "inferred reference"
    if (safe("OK") != "OK" || safe(null) != null) return "safe call"
    if (explicitCompanion("OK") != "OK" || fixedResult("OK").name != "OK") return "typed reference"
    if (fixedArguments("OK").name != "OK") return "type arguments"
    if (unboundExpected(Owner()) != "outer" || pickExpected(Shadowed()) != "outer") return "fallthrough"
    if (companionOnlyExt() != "companionExt") return "companion extension"
    if (propViaNonFun.get() != "companionProp" || companionPropToOuterFun(FallthroughProp()) != "outerFn" || sameStepFn(SameStep()) != "sameStepFn") {
        return "step fallthrough"
    }
    return if (unbound(Owner()) == "outer" && bound() == "companion") "OK" else "receiver selection"
}
