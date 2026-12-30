// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: JVM class files carry the generic `Signature` attribute that this change
// fixes for inherited collection members and `$DefaultImpls` statics.
// A class that takes `contains` and `containsAll` from an interface's body overrides them under the
// signature the collection declaration gives an override, while the interface's `$DefaultImpls`
// statics sign the declared types.
interface Keeps<E> : Collection<E> {
    override val size: Int get() = 1
    override fun isEmpty(): Boolean = false
    override fun iterator(): Iterator<E> = emptyList<E>().iterator()
    override fun contains(element: E): Boolean = true
    override fun containsAll(elements: Collection<E>): Boolean = elements.isEmpty()
}

class Kept<T> : Keeps<T>

interface Sheds : MutableList<CharSequence> {
    override fun removeAll(elements: Collection<CharSequence>): Boolean = elements.isEmpty()
    override fun addAll(elements: Collection<CharSequence>): Boolean = elements.isEmpty()
}

abstract class Shed : Sheds

fun box(): String {
    val kept = Kept<String>()
    if (!kept.contains("a")) return "contains"
    if (!kept.containsAll(emptyList())) return "containsAll"
    return if (kept.containsAll(listOf("a"))) "elements" else "OK"
}
