open class Loud(message: String?, cause: Throwable?) : Throwable(message, cause) {
    override val message: String?
        get() = "O" + super.message
    override val cause: Throwable?
        get() = super.cause
}

fun box(): String {
    val cause = Throwable("x")
    val l = Loud("K", cause)
    if (l.cause !== cause) return "fail cause"
    return l.message ?: "fail null"
}
