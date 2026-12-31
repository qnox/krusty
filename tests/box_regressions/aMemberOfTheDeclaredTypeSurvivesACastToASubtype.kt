// A cast to a subtype of the operand's declared type adds the cast type's members to the
// declared type's: a member the declared type takes the argument with still wins over an
// extension, as `Set<Any?>.contains(Long?)` does after a cast to `Set<Long>`.
interface Source<out E> {
    fun take(element: @UnsafeVariance E): String
}

fun <T> Source<T>.take(element: Any?): String = "extension"

class Mixed : Source<Any?> {
    override fun take(element: Any?): String = "member"
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val source: Source<Any?> = Mixed()
    val absent: Long? = null
    source as Source<Long>
    if (source.take(absent) != "member") return "call: ${source.take(absent)}"
    if (source.take(7L) != "member") return "narrowed argument: ${source.take(7L)}"

    val set: Set<Any?> = setOf<Any?>(null, 7L)
    set as Set<Long>
    if (absent !in set) return "in"
    if (!set.contains(absent)) return "contains"
    val projected = projectedReceiverStaysProjected()
    if (projected != "extension") return "projected: $projected"
    return overrideStaysSelected()
}

interface Sink<E> {
    fun put(element: E): String
}

fun <T> Sink<T>.put(element: Any?): String = "extension"

class Everything : Sink<Any?> {
    override fun put(element: Any?): String = "member"
}

// The declared type reads `out`, so its `put` accepts nothing and the extension is called.
@Suppress("UNCHECKED_CAST")
fun projectedReceiverStaysProjected(): String {
    val sink: Sink<out Any?> = Everything()
    val absent: String? = null
    sink as Sink<String>
    return sink.put(absent)
}

open class Base {
    open fun value(): Any = "base"
}

open class Middle : Base() {
    override fun value(): String = "middle"
}

class Leaf : Middle()

// The narrowed type's override hides the declared type's member of the same slot.
fun overrideStaysSelected(): String {
    val base: Base = Leaf()
    return if (base is Leaf && base.value().length == 6) "OK" else "override"
}
