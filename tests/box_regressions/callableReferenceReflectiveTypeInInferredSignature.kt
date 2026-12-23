import kotlin.reflect.KFunction1
import kotlin.reflect.KSuspendFunction1

fun shout(s: String): String = s + "!"
suspend fun later(s: String) {}

fun <A, B> nameOf(reference: KFunction1<A, B>): String = reference.name
fun <A, B> viaLambda(supplier: () -> KFunction1<A, B>): KFunction1<A, B> = supplier()
fun <A, B> viaSuspend(supplier: suspend () -> KSuspendFunction1<A, B>): Int = 1

fun direct() = nameOf(::shout)
fun inLambda() = viaLambda { ::shout }
fun inSuspendLambda() = viaSuspend { ::later }
val standalone = ::shout

fun box(): String {
    if (direct() != "shout") return "direct: " + direct()
    if (inLambda()("a") != "a!") return "lambda"
    if (inSuspendLambda() != 1) return "suspend"
    val typed: KFunction1<String, String> = standalone
    if (typed("b") != "b!") return "standalone"
    return "OK"
}
