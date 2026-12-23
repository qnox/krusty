@Suppress("UNCHECKED_CAST")
fun <T : Any> makeValue(): T = "ok" as T

@Suppress("UNCHECKED_CAST")
fun <T : Number> makeNumber(): T = 42 as T

@Suppress("UNCHECKED_CAST")
fun <T : CharSequence> makeCharSeq(): T = "ok" as T

class Box(val x: String)

class DefaultBox(val a: String, val tag: String = "def")

class PairBox<T>(val first: T, val second: T)

class SingleBox<T>(val value: T)

class BoundedPairBox<T : CharSequence>(val first: T, val second: T)

class BoundedSingleBox<T : CharSequence>(val value: T)

class OverBox {
    val label: String

    constructor(b: Boolean) {
        label = "b:$b"
    }

    constructor(n: Int) {
        label = "n:$n"
    }
}

class VarargBox(vararg val items: String)

class FactoryBox private constructor(val v: String) {
    companion object {
        fun of(s: String): FactoryBox = FactoryBox(s)
    }
}

val topPositional = Box(makeValue())
val topNamed = Box(x = makeValue())
val topDefault = DefaultBox(a = makeValue())
val topPair = PairBox("hi", makeValue())
val topPairRev = PairBox(makeValue(), "hi")
val topSingle = SingleBox<String>(makeValue())
val seedCs: CharSequence = "hi"
val topBoundedPair = BoundedPairBox(seedCs, makeCharSeq())
val topBoundedPairRev = BoundedPairBox(makeCharSeq(), seedCs)
val topBoundedSingle = BoundedSingleBox<CharSequence>(makeCharSeq())
val topOver = OverBox(makeNumber())
val topVararg = VarargBox(makeValue(), makeValue())
val topFactory = FactoryBox.of(makeValue())

fun topExprNamed() = Box(x = makeValue())
fun topWithDefault(b: Box = Box(x = makeValue())): String = b.x

class Holder {
    private val privNamed = Box(x = makeValue())
    val memPair = PairBox("m", makeValue())
    val memBoundedPair = BoundedPairBox(seedCs, makeCharSeq())
    fun readPriv(): String = privNamed.x
    fun memExpr() = DefaultBox(a = makeValue())
}

fun box(): String {
    if (topPositional.x != "ok") return "topPositional"
    if (topNamed.x != "ok") return "topNamed"
    if (topDefault.a != "ok" || topDefault.tag != "def") return "topDefault"
    if (topPair.first.length != 2 || topPair.second.length != 2) return "topPair"
    if (topPairRev.first.length != 2 || topPairRev.second.length != 2) return "topPairRev"
    if (topSingle.value.length != 2) return "topSingle"
    if (topBoundedPair.first.length != 2 || topBoundedPair.second.length != 2) return "topBoundedPair"
    if (topBoundedPairRev.first.length != 2 || topBoundedPairRev.second.length != 2) return "topBoundedPairRev"
    if (topBoundedSingle.value.length != 2) return "topBoundedSingle"
    if (topOver.label != "n:42") return "topOver: ${topOver.label}"
    if (topVararg.items.size != 2 || topVararg.items[0] != "ok" || topVararg.items[1] != "ok") return "topVararg"
    if (topFactory.v != "ok") return "topFactory"
    if (topExprNamed().x != "ok") return "topExprNamed"
    if (topWithDefault() != "ok") return "topWithDefault"

    val h = Holder()
    if (h.readPriv() != "ok") return "privNamed"
    if (h.memPair.first.length != 1 || h.memPair.second.length != 2) return "memPair"
    if (h.memBoundedPair.first.length != 2 || h.memBoundedPair.second.length != 2) return "memBoundedPair"
    val d = h.memExpr()
    if (d.a != "ok" || d.tag != "def") return "memExpr"

    return "OK"
}
