// A private constructor that takes a value class, called from a nested class and from its own.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Token(val text: String)

class Session private constructor(val token: Token, val attempt: Int) {
    fun retry() = Session(token, attempt + 1)

    class Opener {
        fun open(token: Token) = Session(token, 1)

        fun reopen(previous: Session) = Session(previous.token, previous.attempt + 1)
    }
}

fun box(): String {
    val opener = Session.Opener()
    val first = opener.open(Token("OK"))
    if (first.attempt != 1) return "Fail first attempt: ${first.attempt}"
    val second = opener.reopen(first)
    if (second.attempt != 2) return "Fail second attempt: ${second.attempt}"
    val third = second.retry()
    if (third.attempt != 3) return "Fail third attempt: ${third.attempt}"
    return third.token.text
}
