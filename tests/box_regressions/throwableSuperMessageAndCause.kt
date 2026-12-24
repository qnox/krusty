class Wrapped(message: String?, cause: Throwable?) : Throwable(message, cause) {
    fun message2(): String? = super.message
    fun cause2(): Throwable? = super.cause
}

fun box(): String {
    val w = Wrapped("O", Throwable("K"))
    if (w.message2() != "O") return "fail message"
    val cause = w.cause2() ?: return "fail null cause"
    return "O" + cause.message
}
