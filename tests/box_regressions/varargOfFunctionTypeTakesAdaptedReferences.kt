// Each argument packed into a `vararg` of function type has the element's function type, so a
// callable reference adapts to it (a constructor's defaulted parameter is omitted) and a lambda
// takes its parameter types from it, whether the vararg is declared by a member, a top-level
// function or a library dependency (`compareValuesBy`), behind a typealias, and when a later parameter has a default.
class Services(val name: String)

typealias Constructor<T> = (Services) -> T

abstract class Suppressor(val services: Services) {
    abstract fun describe(): String
}

class Black(services: Services, val tag: String? = null, val extra: List<String>? = null) :
    Suppressor(services) {
    override fun describe() = "black:${services.name}:${tag ?: "-"}"
}

class White(services: Services) : Suppressor(services) {
    override fun describe() = "white:${services.name}"
}

class Builder {
    val constructors = mutableListOf<Constructor<Suppressor>>()

    fun use(vararg suppressors: Constructor<Suppressor>, insertAtFirst: Boolean = false) {
        if (insertAtFirst) constructors.addAll(0, suppressors.asList()) else constructors += suppressors
    }
}

fun scale(value: Int, factor: Int = 2) = value * factor

fun applyAll(vararg steps: (Int) -> Int): Int = steps.fold(1) { value, step -> step(value) }

fun Builder.describeAll(services: Services) = constructors.joinToString(",") { it(services).describe() }

fun box(): String {
    val builder = Builder()
    builder.use(::Black)
    builder.use(::White, insertAtFirst = true)
    builder.use({ services -> White(Services(services.name + "!")) })
    val described = builder.describeAll(Services("s"))
    if (described != "white:s,black:s:-,white:s!") return "members: $described"

    val folded = applyAll(::scale, { it + 1 }, ::scale)
    if (folded != 6) return "top-level: $folded"

    val compared = compareValuesBy("a", "bb", { it.length }, String::length)
    if (compared >= 0) return "dependency: $compared"
    val tied = compareValuesBy("ab", "cd", { it.length }, String::length)
    if (tied != 0) return "tied: $tied"
    return "OK"
}
