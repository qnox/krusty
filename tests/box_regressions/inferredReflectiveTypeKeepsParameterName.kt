import kotlin.reflect.KFunction1

fun shout(s: String): String = s + "!"
fun whisper(t: String): String = t.lowercase()

fun <A, B> viaRef(r: KFunction1<A, B>): KFunction1<A, B> = r
fun <T> pick(first: T, second: T): T = first
fun <T> same(value: T): T = value

val declared: KFunction1<String, String> = ::shout

// A reflective reference's parameter names are attributes of its type arguments, so a type
// variable bound from the reference keeps them in an inferred declaration.
val standalone = ::shout
fun viaDirect() = viaRef(::shout)
val viaProperty = viaRef(::shout)
fun viaSame() = same(::shout)
fun viaNested() = same(same(::shout))
fun viaList() = listOf(::shout)
fun viaPick() = pick(::shout, ::shout)
// Candidates that all carry a name: the first one is kept.
fun viaTwoNames() = pick(::shout, ::whisper)
fun viaTwoReferences() = pick(viaRef(::shout), viaRef(::whisper))
// A candidate without a name (a declared type) drops it, as do explicit type arguments.
fun viaDeclared() = pick(::shout, declared)
fun viaExplicit() = viaRef<String, String>(::shout)
fun viaExplicitSame() = same<KFunction1<String, String>>(::shout)

fun box(): String {
    val results = listOf(
        standalone("a"), viaDirect()("b"), viaProperty("c"), viaSame()("d"), viaNested()("e"),
        viaPick()("g"), viaTwoNames()("h"), viaTwoReferences()("i"),
        viaDeclared()("j"), viaExplicit()("k"), viaExplicitSame()("l"),
    )
    if (viaList().size != 1) return "viaList"
    return if (results.all { it.endsWith("!") }) "OK" else results.toString()
}
