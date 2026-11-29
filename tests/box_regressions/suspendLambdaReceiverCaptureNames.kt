// A suspend lambda's receiver, captured by a lambda, an anonymous object and another suspend
// lambda written inside it. kotlinc turns the suspend lambda into a class whose receiver is an
// ordinary parameter, so each capture is named as a captured value's. A plain lambda's receiver,
// captured the same way, keeps the receiver spelling.
import kotlin.coroutines.*

class Scope(val name: String)

fun later(f: () -> String): String = f()

interface Source {
    fun read(): String
}

suspend fun <T> scoped(block: suspend Scope.() -> T): T = Scope("O").block()

suspend fun <T> nested(block: suspend () -> T): T = block()

fun <T> plain(block: Scope.() -> T): T = Scope("K").block()

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var captured = ""
    builder {
        captured = scoped {
            val source = object : Source {
                override fun read(): String = name
            }
            later { name } + source.read() + nested { name }
        }
    }
    val plainCapture = plain { later { name } }
    return if (captured == "OOO" && plainCapture == "K") "OK" else captured + plainCapture
}
