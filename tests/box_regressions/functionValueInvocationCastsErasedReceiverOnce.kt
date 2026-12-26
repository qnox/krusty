import kotlin.reflect.KFunction1

fun shout(s: String): String = s + "!"

fun references(): List<KFunction1<String, String>> = listOf(::shout)
fun lambdas(): List<(String) -> String> = listOf { it + "?" }

// A function value read from an erased generic result is cast once, to the interface the
// invocation dispatches on; a reflective reference type is not an intermediate stop.
fun viaSingle(): String = references().single()("a")
fun viaIndex(): String = references()[0]("b")
fun viaLambda(): String = lambdas().single()("c")

fun box(): String {
    if (viaSingle() != "a!") return "viaSingle"
    if (viaIndex() != "b!") return "viaIndex"
    if (viaLambda() != "c?") return "viaLambda"
    return "OK"
}
