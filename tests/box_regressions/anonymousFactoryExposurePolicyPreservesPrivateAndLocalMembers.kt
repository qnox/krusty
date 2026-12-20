
interface Token<T> { fun value(): T }
interface Marker
open class Base<T>(val stored: T)
private fun <T> copy(value: T) = object : Token<T> {
    override fun value(): T = value
    val extra: T = value
}
private inline fun inlineCopy(value: Int) = object : Token<Int> {
    override fun value(): Int = value
}
private fun noParentCopy() = object { val extra = "OK" }
private fun multipleCopy() = object : Token<Int>, Marker {
    override fun value(): Int = 7
}
private fun baseCopy() = object : Base<Int>(7), Marker {}
fun exposed() = copy(7)
fun exposedInline() = inlineCopy(7)
fun noParent() = noParentCopy()
fun multipleParents(): Any = multipleCopy()
fun baseParent(): Base<Int> = baseCopy()
fun direct() = object : Token<Int> { override fun value(): Int = 7 }
fun localMember(): String {
    class Local { fun create() = object { val extra = "OK" } }
    return Local().create().extra
}
fun box(): String = if (copy(7).extra == 7 && exposed().value() == 7 &&
    exposedInline().value() == 7 && direct().value() == 7 && localMember() == "OK")
    "OK" else "value"
