// Each occurrence of a projected value used as an argument is captured on its own, so the same
// `w` twice in one call needs no relation between its captures to infer the call's variable.
interface Out<out T> {
    fun describe(): String
}

class Box(private val text: String) : Out<String> {
    override fun describe() = text
}

fun <X> select(vararg x: X): X = x[0]

fun <E> myE(): Out<E>? = null

fun <T> pick(first: Out<T>, second: Out<T>): Out<T> = second

fun elvis(w: Out<*>): String = select(w, myE() ?: w).describe()

fun twice(w: Out<*>): String = pick(w, w).describe()

fun box(): String {
    val w: Out<*> = Box("O")
    return elvis(w) + twice(Box("K"))
}
