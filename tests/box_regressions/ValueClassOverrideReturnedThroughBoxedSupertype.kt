// WITH_STDLIB
OPTIONAL_JVM_INLINE_ANNOTATION
value class Score(val raw: Int)

interface ComparableSource {
    fun getU(): Comparable<UInt>
    val uProp: Comparable<UInt>
}

class UnsignedSource : ComparableSource {
    override fun getU(): UInt = 13u
    override val uProp: UInt get() = 14u
}

interface AnySource {
    fun get(): Any
    val prop: Any
}

class ScoreSource : AnySource {
    override fun get(): Score = Score(21)
    override val prop: Score get() = Score(22)
}

class UnsignedAnySource : AnySource {
    override fun get(): UInt = 31u
    override val prop: UInt get() = 32u
}

fun box(): String {
    val comparable: ComparableSource = UnsignedSource()
    if (comparable.getU() != 13u as Comparable<UInt>) return "function through Comparable: ${comparable.getU()}"
    if (comparable.uProp != 14u as Comparable<UInt>) return "property through Comparable: ${comparable.uProp}"

    val score: AnySource = ScoreSource()
    if (score.get() != Score(21)) return "value class function through Any: ${score.get()}"
    if (score.prop != Score(22)) return "value class property through Any: ${score.prop}"

    val unsigned: AnySource = UnsignedAnySource()
    if (unsigned.get() != 31u as Any) return "unsigned function through Any: ${unsigned.get()}"
    if (unsigned.prop != 32u as Any) return "unsigned property through Any: ${unsigned.prop}"
    return "OK"
}
