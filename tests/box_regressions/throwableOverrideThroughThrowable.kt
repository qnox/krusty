open class Loud(message: String?) : Throwable(message) {
    override val message: String?
        get() = "Loud: " + super.message
}

class Louder(message: String?) : Loud(message) {
    override val message: String?
        get() = "Louder: " + super.message
}

class Caused(private val own: Throwable?) : Exception("kept") {
    override val cause: Throwable? = own
}

fun messageOf(t: Throwable): String? = t.message
fun causeOf(t: Throwable): Throwable? = t.cause

fun box(): String {
    if (messageOf(Loud("a")) != "Loud: a") return "fail loud"
    if (messageOf(Louder("b")) != "Louder: Loud: b") return "fail louder"
    if (messageOf(Throwable("c")) != "c") return "fail plain"
    if (messageOf(IllegalStateException("d")) != "d") return "fail runtime subclass"
    val inner = Throwable("inner")
    if (causeOf(Caused(inner)) !== inner) return "fail cause"
    if (causeOf(Caused(null)) != null) return "fail null cause"
    if (messageOf(Caused(inner)) != "kept") return "fail inherited message"
    return "OK"
}
