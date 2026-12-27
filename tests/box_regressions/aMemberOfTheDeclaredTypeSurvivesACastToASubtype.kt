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
    return "OK"
}
