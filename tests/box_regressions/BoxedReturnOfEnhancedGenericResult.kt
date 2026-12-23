// An override of a generic member returns its primitive result in the boxed slot of the erased
// declaration. The element a Java collection returns keeps its reference: it is checked for null
// and cast to the wrapper, and is not unboxed to be boxed again.
interface Source<T> {
    fun get(index: Int): T
}

class ExpressionBody(private val backing: ArrayList<Int>) : Source<Int> {
    override fun get(index: Int): Int = backing[index]
}

class BlockBody(private val backing: ArrayList<Int>) : Source<Int> {
    override fun get(index: Int): Int {
        return backing[index]
    }
}

class ListBody(private val backing: List<Int>) : Source<Int> {
    override fun get(index: Int): Int = backing[index]
}

fun box(): String {
    val values = arrayListOf(7, 8, 9)
    val sources: List<Source<Int>> = listOf(ExpressionBody(values), BlockBody(values), ListBody(values))
    for ((index, source) in sources.withIndex()) {
        if (source.get(1) != 8) return "Fail $index: ${source.get(1)}"
    }
    return "OK"
}
