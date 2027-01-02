// A return-only type parameter may be inferred to an intersection of the expected type and a bound
// the expected type is not under: a primitive, or an enclosing declaration's type parameter.
fun <T : CharSequence> top(): T = TODO()

class Owner<S> {
    fun <T : S> member(): T = TODO()

    fun cast() {
        val value = member() as String
    }
}

fun <S> unreached() {
    fun <T : S> local(): T = TODO()

    val number = local() as Int
    val text = local() as String
    val primitive = top() as Int
    val declared: Int = top()
}

// A covariant occurrence bounds the variable from above too.
fun <V : CharSequence> list(): List<V> = TODO()

fun covariant() {
    val numbers: List<Int> = list()
}

// An `out` projection in the expected type bounds it from above too.
interface Low
interface Other
interface Box<T>
class Stored<T> : Box<T>

fun <T : Low> stored(): Box<T> = Stored()

fun projected() {
    val box: Box<out Other> = stored()
}

val topProjected: Box<out Other> = stored()

// A candidate the result reaches only that way ranks below every ordinary one, for a function, a
// member and a constructor, in a body and in a property signature.
@Suppress("UNCHECKED_CAST")
fun <T : Number> number(): T = 42 as T

fun pick(x: Boolean) = "b"
fun pick(x: Int) = "n"

class Built {
    val label: String

    constructor(x: Boolean) {
        label = "b"
    }

    constructor(x: Int) {
        label = "n"
    }
}

class Member {
    fun pick(x: Boolean) = "b"
    fun pick(x: Int) = "n"

    companion object {
        fun choose(x: Boolean) = "b"
        fun choose(x: Int) = "n"
    }
}

object Named {
    fun pick(vararg flags: Boolean, value: Int) = "n"
    fun pick(value: Number) = "w"
}

fun named(vararg flags: Boolean, value: Int) = "n"
fun named(value: Number) = "w"

object Variadic {
    fun pick(vararg x: Boolean) = "b"
    fun pick(x: Int) = "n"
}

val topPick = pick(number())
val topBuilt = Built(number())
val topMember = Member().pick(number())
val topCompanion = Member.choose(number())
val topVariadic = Variadic.pick(number())

val topNamed = named(value = number()) + named(true, value = number()) +
    Named.pick(value = number()) + Named.pick(true, value = number())

fun box(): String {
    projected()
    topProjected.toString()
    if (topNamed != "nnnn") return "named in signatures: $topNamed"
    val namedInBody = named(value = number()) + named(true, value = number()) +
        Named.pick(value = number()) + Named.pick(true, value = number())
    if (namedInBody != "nnnn") return "named: $namedInBody"
    val inSignatures = topPick + topBuilt.label + topMember + topCompanion + topVariadic
    if (inSignatures != "nnnnn") return "signatures: $inSignatures"
    val inBody = pick(number()) + Built(number()).label + Member().pick(number()) +
        Member.choose(number()) + Variadic.pick(number())
    if (inBody != "nnnnn") return "body: $inBody"
    return "OK"
}
