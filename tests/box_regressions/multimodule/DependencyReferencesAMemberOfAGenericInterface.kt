// A library function reaches a member of a generic interface through a bound reference whose
// result names the function's own formals (`R?`), and the consumer lowers it from the library's
// KLIB: the reference's function type is declared over formals of the library declaration.
// MODULE: lib
interface Accessor<in T, R> {
    fun getter(target: T): R?
}

class Length : Accessor<String, Int> {
    override fun getter(target: String): Int? = if (target.isEmpty()) null else target.length
}

class Reader<T, R>(private val accessor: Accessor<T, R>) {
    fun read(): (T) -> R? = accessor::getter
}

fun <T, R> readerOf(accessor: Accessor<T, R>): (T) -> R? = accessor::getter

// MODULE: main(lib)
fun box(): String {
    val direct = readerOf(Length())
    if (direct("abc") != 3) return "direct: ${direct("abc")}"
    if (direct("") != null) return "empty: ${direct("")}"
    val member = Reader(Length()).read()
    if (member("hello") != 5) return "member: ${member("hello")}"
    return "OK"
}
