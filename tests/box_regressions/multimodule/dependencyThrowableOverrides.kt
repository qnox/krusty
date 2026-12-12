// MODULE: lib
open class Loud(private val tag: String) : Throwable("base") {
    override val message: String?
        get() = "Loud " + tag
}

open class Rooted(own: Throwable?) : Exception("rooted") {
    override val cause: Throwable? = own
}

// MODULE: main(lib)
class Louder(tag: String, private val tag2: String) : Loud(tag) {
    override val message: String?
        get() = "Louder " + tag2
}

class Wrapped(inner: Throwable?) : Rooted(inner)

fun messageOf(t: Throwable): String? = t.message
fun causeOf(t: Throwable): Throwable? = t.cause

fun box(): String {
    if (messageOf(Loud("a")) != "Loud a") return "fail library override"
    if (messageOf(Louder("b", "x")) != "Louder x") return "fail override of an override"
    val inner = Throwable("inner")
    if (causeOf(Rooted(inner)) !== inner) return "fail library cause"
    if (causeOf(Wrapped(inner)) !== inner) return "fail inherited cause override"
    if (messageOf(Wrapped(inner)) != "rooted") return "fail inherited message"
    if (!Louder("c", "y").toString().endsWith(": Louder y")) return "fail rendering"
    return "OK"
}
