// A bridge from a generic member hands on the null of a nullable value class as the null its
// carrier holds.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

interface Slots<T> {
    fun put(index: Int, value: T): String
    fun swap(value: T, other: T): T
}

class Names : Slots<Name?> {
    override fun put(index: Int, value: Name?): String = "$index ${value?.text}"
    override fun swap(value: Name?, other: Name?): Name? = other ?: value
}

abstract class Holder<T> {
    abstract fun hold(value: T): Boolean
}

class NameHolder : Holder<Name?>() {
    override fun hold(value: Name?): Boolean = value == null
}

fun <T> through(slots: Slots<T>, first: T, second: T): String =
    slots.put(1, first) + " " + slots.put(2, second) + " " + slots.swap(first, second)

fun box(): String {
    val both = through(Names(), Name("a"), null)
    if (both != "1 a 2 null Name(text=a)") return "Fail both: $both"
    val none = through(Names(), null, null)
    if (none != "1 null 2 null null") return "Fail none: $none"
    val holder: Holder<Name?> = NameHolder()
    if (!holder.hold(null) || holder.hold(Name("b"))) return "Fail holder"
    return "OK"
}
