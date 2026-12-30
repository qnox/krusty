// `as` to a supertype proves nothing new: the value keeps its narrower type, so its members and
// the overloads it selects are unchanged.

abstract class Base<T> {
    abstract val v: T
    abstract fun f(): T
}

class Text : Base<String>() {
    override val v = "v"
    override fun f() = "f"
}

fun which(x: String) = "S"
fun which(x: Any?) = "A"

fun generic(): String {
    val text = Text()
    text as Base<*>
    return which(text.v) + which(text.f())
}

fun parameter(text: Text): String {
    text as Base<*>
    return which(text.f())
}

fun plain(s: String): String {
    s as CharSequence
    return which(s)
}

fun nullableTarget(s: String): String {
    s as Any?
    return which(s)
}

fun box(): String {
    val got = generic() + parameter(Text()) + plain("") + nullableTarget("")
    return if (got == "SSSSS") "OK" else got
}
