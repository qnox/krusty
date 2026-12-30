// WITH_STDLIB
// TARGET_BACKEND: JVM

// A `Nothing`-returning override of a collection member is signed with its own types, and the
// type-safe member the JVM calls is a final bridge to it that guards the argument.
class NothingCollection<T>(val x: Int) : MutableCollection<T> {
    override val size: Int
        get() = TODO()

    override fun clear() = TODO()
    override fun addAll(elements: Collection<T>) = true
    override fun add(element: T) = TODO()
    override fun isEmpty() = TODO()
    override fun iterator() = TODO()
    override fun retainAll(elements: Collection<T>) = TODO()
    override fun removeAll(elements: Collection<T>) = TODO()
    override fun remove(element: T) = TODO()
    override fun containsAll(elements: Collection<T>) = TODO()
    override fun contains(element: T) = TODO()
}

// The special `remove(int)` bridge of a value class forwards to the entry of `removeAt`, and keeps
// that member's declaration annotations.
OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineList<T>(val list: MutableList<T>) : MutableList<T> by list

fun box(): String {
    if (!NothingCollection<String>(1).addAll(setOf("b"))) return "Fail 1"

    val inlineList = InlineList(mutableListOf("a1")).also { it.addAll(0, listOf("a2", "a3")) }
    if (inlineList.list != listOf("a2", "a3", "a1")) return "Fail 2"
    if (inlineList.removeAt(0) != "a2") return "Fail 3"
    return "OK"
}
