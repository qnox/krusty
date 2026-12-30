// WITH_STDLIB
// A call through a star whose type parameter has several upper bounds: kotlinc reduces the bounds by
// subtyping when it converts the type to IR, so the safe-call temporary is the bound below the others
// and the cast to it happens where the call result is stored.
interface Narrow<T> where T : Iterable<String>, T : Collection<String> {
    fun narrowed(): T?
}

interface NarrowReversed<T> where T : Collection<String>, T : Iterable<String> {
    fun narrowed(): T?
}

interface Unrelated<T> where T : CharSequence, T : Comparable<String> {
    fun unrelated(): T?
}

class Names(private val names: List<String>) : Narrow<Names>, NarrowReversed<Names>, Collection<String> by names {
    override fun narrowed(): Names? = this
}

class Word(private val word: String) : Unrelated<Word>, CharSequence, Comparable<String> {
    override val length: Int get() = word.length
    override fun get(index: Int): Char = word[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = word.subSequence(startIndex, endIndex)
    override fun unrelated(): Word? = this
    override fun compareTo(other: String): Int = word.compareTo(other)
}

fun sizeOf(narrow: Narrow<*>): Int? = narrow.narrowed()?.size
fun sizeOfReversed(narrow: NarrowReversed<*>): Int? = narrow.narrowed()?.size
fun sizeOfNonNull(narrow: Narrow<*>): Int = narrow.narrowed()!!.size
fun lengthOf(unrelated: Unrelated<*>): Int? = unrelated.unrelated()?.length

fun box(): String {
    if (sizeOf(Names(listOf("x", "y"))) != 2) return "FAIL sizeOf"
    if (sizeOfReversed(Names(listOf("x", "y", "z"))) != 3) return "FAIL sizeOfReversed"
    if (sizeOfNonNull(Names(listOf("x"))) != 1) return "FAIL sizeOfNonNull"
    if (lengthOf(Word("four")) != 4) return "FAIL lengthOf"
    return "OK"
}
