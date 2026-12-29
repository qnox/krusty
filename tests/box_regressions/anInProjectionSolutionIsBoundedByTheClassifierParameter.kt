// An `in` projection's capture is bounded by the classifier parameter's own bound, so a formal
// with the same bound accepts it.
interface Inv<T : CharSequence> {
    fun tag(): String
}

class Impl<T : CharSequence>(private val value: String) : Inv<T> {
    override fun tag(): String = value
}

fun <E : CharSequence> id(i: Inv<E>): Inv<E> = i

fun <F : CharSequence> read(i: Inv<F>): String = i.tag()

fun direct(x: Inv<in String>): String = read(id(x))

fun held(x: Inv<in String>): String {
    val y = id(x)
    return read(y)
}

fun box(): String = direct(Impl<String>("O")) + held(Impl<CharSequence>("K"))
