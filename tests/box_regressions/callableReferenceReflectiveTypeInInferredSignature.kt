import kotlin.reflect.KFunction1
import kotlin.reflect.KSuspendFunction1

fun shout(s: String): String = s + "!"
suspend fun later(s: String) {}

fun <A, B> nameOf(reference: KFunction1<A, B>): String = reference.name
fun <A, B> viaLambda(supplier: () -> KFunction1<A, B>): String = supplier().name
fun <A, B> suspendNameOf(reference: KSuspendFunction1<A, B>): String = reference.name

fun direct() = nameOf(::shout)
fun inLambda() = viaLambda { ::shout }
fun directSuspend() = suspendNameOf(::later)
val standalone = ::shout

fun box(): String {
    if (direct() != "shout") return "direct: " + direct()
    if (inLambda() != "shout") return "lambda: " + inLambda()
    if (directSuspend() != "later") return "suspend: " + directSuspend()
    val typed: KFunction1<String, String> = standalone
    if (typed("b") != "b!") return "standalone"
    return "OK"
}
