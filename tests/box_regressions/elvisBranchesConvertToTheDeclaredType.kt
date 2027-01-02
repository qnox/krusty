interface Wide { fun tag(): String }
sealed interface Narrow : Wide {
    class Left(val n: String) : Narrow { override fun tag() = "left $n" }
    class Right(val l: Left) : Narrow { override fun tag() = "right ${l.n}" }
}

fun left(k: Any): Narrow.Left = Narrow.Left(k.toString())
fun maybeRight(k: Any): Narrow.Right? = if (k == "r") Narrow.Right(left(k)) else null

fun plain(k: Any): Wide {
    val r: Wide = maybeRight(k) ?: left(3)
    return r
}

fun overSafeCall(k: Any?): Wide {
    val r: Wide = k?.let { maybeRight(it) } ?: left(4)
    return r
}

fun overSafeCallWithBranches(k: Any?): Wide {
    val r: Wide = k?.let { if (it is String) Narrow.Right(left(1)) else left(2) } ?: left(3)
    return r
}

fun keep(wide: Wide? = null, n: Int = 0): String = wide?.tag() ?: "none $n"

fun safeCallArgument(k: String?): String = keep(wide = k?.let { Narrow.Left(it) })

fun <R> resultOf(block: () -> R): R = block()

fun chain(a: String?, b: String?): CharSequence {
    val r: CharSequence = a ?: b ?: "z"
    return r
}

fun lambdaResultVariable(a: Narrow.Left?, b: Wide): Wide = resultOf<Wide> { a ?: b }

fun pick(f: () -> Wide): Wide = f()

fun lambdaResultDeclared(a: Narrow.Left?, b: Wide): Wide = pick { a ?: b }

fun neverNull(v: String?): CharSequence = v ?: throw IllegalArgumentException("none")

fun fromMap(m: Map<String, String>, k: String): CharSequence = m[k] ?: throw IllegalStateException("missing")

open class Shape
class Circle : Shape()

fun smartCastArm(f: Shape, o: Circle?): Shape = if (f is Circle) o ?: f else f

open class W
class WA : W()
class WB : W()

fun nestedA(x: WA?, y: WB?): W? = x ?: y ?: throw Error()
fun nestedB(x: WA?, y: WB?): W = x ?: y ?: error("no")

interface NI
class NC : NI
class ND : NI

fun nestedD(x: NC?, y: ND?): NI? = x ?: y ?: throw Error()
fun nestedE(x: NC?, y: ND?): NI? { return x ?: y ?: return null }
fun nestedF(x: NC?, y: ND?): NI = x ?: y ?: ND()

var reifiedAs: String? = null

inline fun <reified T : Any> decode(): T? {
    reifiedAs = T::class.simpleName
    return null
}

sealed interface Snapshot {
    class Unknown : Snapshot
    companion object {
        val UNKNOWN = Unknown()
    }
}

fun reifiedThroughLambdaResult(): List<String?> {
    val seen = mutableListOf<String?>()
    reifiedAs = null
    val direct: Snapshot = decode() ?: Snapshot.UNKNOWN
    seen.add(reifiedAs)
    reifiedAs = null
    val viaRun: Snapshot = run { decode() ?: Snapshot.UNKNOWN }
    seen.add(reifiedAs)
    reifiedAs = null
    val viaNested: Snapshot = run { run { decode() ?: Snapshot.UNKNOWN } }
    seen.add(reifiedAs)
    return seen
}

interface Sink
open class SinkBase : Sink
class SinkLeft : SinkBase()
class SinkRight : SinkBase()

fun takeSink(sink: Sink) = if (sink is SinkLeft) 1 else 2

fun joinedForSink(left: SinkLeft?, right: SinkRight) = takeSink(left ?: right)

interface S
open class A : S
class B : A()
class D : A()
fun ts(s: S) = 1
fun c(b: B?, d: D?) = ts(b ?: d ?: A())

fun takeChars(chars: CharSequence) = chars.length

fun joinedForChars(text: String?, builder: StringBuilder) = takeChars(text ?: builder)

fun takeIterable(items: Iterable<String>): Int = items.count()

fun argument(items: List<String>?): Int = takeIterable(items ?: emptyList())

fun collected(sink: MutableCollection<String>, source: Set<String>?): Int {
    sink.addAll(source?.toList() ?: emptyList())
    return sink.size
}

fun joined(first: Set<String>?, second: Set<String>?): Int =
    ((first?.toList() ?: emptyList()) + (second?.toList() ?: emptyList())).size

fun closedFallback(sink: MutableList<String>, source: Iterable<String>?, other: List<String>): Int {
    sink.addAll(source?.toList() ?: other)
    sink.addAll(source?.toList() ?: listOf("none"))
    return sink.size
}

fun appended(sink: MutableCollection<String>, source: Set<String>?): Int {
    sink += source?.toList() ?: emptyList()
    return sink.size
}

fun box(): String {
    val wa = WA()
    val wb = WB()
    if (nestedA(wa, wb) !== wa || nestedA(null, wb) !== wb || nestedB(wa, null) !== wa || nestedB(null, wb) !== wb) return "fail nested W"
    val nc = NC()
    val nd = ND()
    if (nestedD(nc, nd) !== nc || nestedD(null, nd) !== nd || nestedE(null, nd) !== nd || nestedE(null, null) != null) return "fail nested I"
    if (nestedF(nc, nd) !== nc || nestedF(null, nd) !== nd) return "fail nested F"
    if (reifiedThroughLambdaResult() != listOf("Snapshot", "Snapshot", "Snapshot")) return "fail reified ${reifiedThroughLambdaResult()}"

    val results = listOf(plain("r"), plain("x"), overSafeCall("r"), overSafeCall("x"), overSafeCall(null))
        .map { it.tag() }
    if (results != listOf("right r", "left 3", "right r", "left 4", "left 4")) return "fail $results"
    val branches = listOf(overSafeCallWithBranches("s"), overSafeCallWithBranches(7), overSafeCallWithBranches(null))
        .map { it.tag() }
    if (branches != listOf("right 1", "left 2", "left 3")) return "fail $branches"
    if (safeCallArgument("q") != "left q" || safeCallArgument(null) != "none 0") return "fail safe call"
    if (chain(null, null) != "z" || chain(null, "b") != "b" || chain("a", "b") != "a") return "fail chain"
    if (lambdaResultVariable(null, left(5)).tag() != "left 5" || lambdaResultVariable(left(6), left(5)).tag() != "left 6") return "fail variable result"
    if (lambdaResultDeclared(null, left(7)).tag() != "left 7") return "fail declared result"
    if (neverNull("n") != "n" || fromMap(mapOf("a" to "b"), "a") != "b") return "fail never null"
    var thrown = 0
    try { neverNull(null) } catch (e: IllegalArgumentException) { thrown++ }
    try { fromMap(mapOf(), "a") } catch (e: IllegalStateException) { thrown++ }
    if (thrown != 2) return "fail throws"
    val c = Circle()
    if (smartCastArm(c, null) !== c || smartCastArm(Shape(), null) === c) return "fail smart cast arm"
    val d = Circle()
    if (smartCastArm(c, d) !== d) return "fail smart cast arm value"
    if (joinedForSink(SinkLeft(), SinkRight()) != 1 || joinedForSink(null, SinkRight()) != 2) return "fail joined for sink"
    if (c(B(), null) != 1 || c(null, D()) != 1 || c(null, null) != 1) return "fail c"
    if (joinedForChars("ab", StringBuilder("c")) != 2 || joinedForChars(null, StringBuilder("cde")) != 3) return "fail joined for chars"
    if (argument(null) != 0 || argument(listOf("a", "b")) != 2) return "fail argument"
    if (collected(mutableListOf(), null) != 0 || collected(mutableListOf("x"), setOf("a", "b")) != 3) return "fail collected"
    if (appended(mutableListOf(), null) != 0 || appended(mutableListOf("x"), setOf("a")) != 2) return "fail appended"
    if (joined(null, null) != 0 || joined(setOf("a"), setOf("b", "c")) != 3) return "fail joined"
    if (closedFallback(mutableListOf(), null, listOf("o")) != 2 || closedFallback(mutableListOf(), listOf("a"), listOf("o")) != 2) return "fail closed fallback"
    return "OK"
}
