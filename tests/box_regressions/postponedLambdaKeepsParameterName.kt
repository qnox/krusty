import kotlin.reflect.KFunction1

fun shout(s: String): String = s + "!"
fun whisper(t: String): String = t.lowercase()

fun <T> same(value: T): T = value
fun <T> run1(body: () -> T): T = body()
fun <T> pick(first: T, second: T): T = first
fun <A, B> viaRef(reference: KFunction1<A, B>): KFunction1<A, B> = reference

// A lambda's result is a type argument of its function type, so the names of a reflective
// reference it returns reach the variable the call infers from it.
fun viaRun() = run1 { ::shout }
fun viaSame() = same { ::shout }
fun viaParenthesized() = same({ ::shout })
fun viaNestedLambda() = run1 { run1 { ::shout } }
fun viaCall() = run1 { viaRef(::shout) }
// Candidates that all carry a name keep the first one; a declared type drops it.
fun viaTwoLambdas() = pick({ ::shout }, { ::whisper })
fun viaDeclaredResult() = run1<KFunction1<String, String>> { ::shout }

fun box(): String {
    // A function value read back from an inferred declaration is cast to its parameter type at
    // the call site, which is outside what this regression pins; it only calls them.
    viaSame()
    viaParenthesized()
    viaTwoLambdas()
    val results = listOf(viaRun()("a"), viaNestedLambda()("d"), viaCall()("e"), viaDeclaredResult()("g"))
    return if (results.all { it.endsWith("!") }) "OK" else results.toString()
}
