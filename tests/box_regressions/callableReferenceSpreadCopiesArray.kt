// KOTLINC_VERSION: [2.5.0,)
// WITH_STDLIB

fun retain(vararg values: String): Array<out String> = values
fun retainInts(vararg values: Int): IntArray = values
fun String.retainExtension(vararg values: String): Array<out String> = values

class VarargHolder(vararg val values: String) {
    fun retainMember(vararg values: String): Array<out String> = values
}

fun box(): String {
    val source = arrayOf("OK")
    val ints = intArrayOf(42)
    val implicit = ::retain
    val typed: (Array<out String>) -> Array<out String> = ::retain
    val extension: (Array<out String>) -> Array<out String> = "receiver"::retainExtension
    val member: (Array<out String>) -> Array<out String> = VarargHolder()::retainMember
    val constructor: (Array<out String>) -> VarargHolder = ::VarargHolder
    val factory: (Array<out String>) -> Array<String> = ::arrayOf
    fun retainLocal(vararg values: String): Array<out String> = values
    val local: (Array<out String>) -> Array<out String> = ::retainLocal
    val primitive = ::retainInts

    if (implicit(source) === source) return "implicit"
    if (typed(source) === source) return "typed"
    if (extension(source) === source) return "extension"
    if (member(source) === source) return "member"
    if (constructor(source).values === source) return "constructor"
    if (factory(source) === source) return "factory"
    if (local(source) === source) return "local"
    if (primitive(ints) === ints) return "primitive"
    return factory(source)[0]
}
