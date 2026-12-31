// A private constructor built by a function reference and by a suspend lambda, each a class of its
// own on some targets.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

OPTIONAL_JVM_INLINE_ANNOTATION
value class Token(val text: String)

class Plain private constructor(val number: Int) {
    fun reference(): (Int) -> Plain = ::Plain

    fun deferred(): suspend () -> Plain = { Plain(number + 1) }

    companion object {
        fun first() = Plain(1)
    }
}

class Keyed private constructor(val token: Token) {
    fun reference(): (Token) -> Keyed = ::Keyed

    fun deferred(): suspend () -> Keyed = { Keyed(token) }

    companion object {
        fun first() = Keyed(Token("OK"))
    }
}

fun <T : Any> run(block: suspend () -> T): T {
    var value: T? = null
    block.startCoroutine(
        object : Continuation<T> {
            override val context = EmptyCoroutineContext

            override fun resumeWith(result: Result<T>) {
                value = result.getOrThrow()
            }
        },
    )
    return value!!
}

fun box(): String {
    val plain = Plain.first()
    if (plain.reference()(3).number != 3) return "Fail reference"
    if (run(plain.deferred()).number != 2) return "Fail suspend lambda"
    val keyed = Keyed.first()
    if (keyed.reference()(Token("a")).token.text != "a") return "Fail value class reference"
    return run(keyed.deferred()).token.text
}
