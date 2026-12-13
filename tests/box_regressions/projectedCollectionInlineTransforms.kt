// WITH_STDLIB

interface TextRange {
    val startOffset: Int
    val endOffset: Int
}

class RangeItem(
    override val startOffset: Int,
    override val endOffset: Int,
) : TextRange

data class MatchedFragment(val startOffset: Int, val endOffset: Int, val errorCount: Int = 0)

class FList<E>(private val backing: List<E>) : Iterable<E> {
    override fun iterator(): Iterator<E> = backing.iterator()
}

internal fun FList<out TextRange>.undeprecate(): List<MatchedFragment> =
    map { MatchedFragment(it.startOffset, it.endOffset) }

data class FailureNode(
    val message: String?,
    val causes: List<FailureNode>,
) {
    constructor(raw: RawFailure) : this(
        raw.message,
        raw.causes.map { FailureNode(it) },
    )
}

interface RawFailure {
    val message: String?
    val causes: MutableList<out RawFailure>
}

class SimpleFailure(
    override val message: String?,
    override val causes: MutableList<out RawFailure>,
) : RawFailure

interface FailureResult {
    val failures: MutableList<out RawFailure>?
}

class FailureResultImpl(
    override val failures: MutableList<out RawFailure>?,
) : FailureResult

fun convertSafe(result: FailureResult?): List<FailureNode>? =
    result?.run {
        failures?.map { FailureNode(it) }
    }

fun exerciseProjections(): String {
    val ranges: FList<out TextRange> = FList(mutableListOf(RangeItem(1, 3), RangeItem(4, 9)))
    val fragments = ranges.undeprecate()
    if (fragments != listOf(MatchedFragment(1, 3), MatchedFragment(4, 9))) {
        return "FAIL: fragments=$fragments"
    }

    val mutableOut: MutableList<out TextRange> = mutableListOf(RangeItem(2, 5), RangeItem(6, 8))
    val mapped = mutableOut.map { it.endOffset - it.startOffset }
    val filtered = mutableOut.filter { it.startOffset > 3 }.map { it.startOffset }
    val flattened = mutableOut.flatMap { listOf(it.startOffset, it.endOffset) }
    val identity = mutableOut.map { it }
    var visited = 0
    mutableOut.forEach { visited += it.startOffset }
    if (mapped != listOf(3, 2) || filtered != listOf(6) || flattened != listOf(2, 5, 6, 8) || identity.size != 2 || visited != 8) {
        return "FAIL: out"
    }

    val starList: MutableList<*> = mutableListOf("a", null, 3)
    val starMapped = starList.map { it?.toString() ?: "nil" }
    var starVisited = 0
    starList.forEach { if (it != null) starVisited++ }
    if (starMapped != listOf("a", "nil", "3") || starVisited != 2) {
        return "FAIL: star"
    }

    val inList: MutableList<in String> = mutableListOf<CharSequence>("x", "yy")
    val inMapped = inList.map { it?.toString() ?: "nil" }
    var inVisited = ""
    inList.forEach { inVisited += it.toString() }
    if (inMapped != listOf("x", "yy") || inVisited != "xyy") {
        return "FAIL: in"
    }

    val child = SimpleFailure("leaf", mutableListOf())
    val root = SimpleFailure("root", mutableListOf(child))
    val converted = convertSafe(FailureResultImpl(mutableListOf(root)))
    if (converted != listOf(FailureNode("root", listOf(FailureNode("leaf", emptyList()))))) {
        return "FAIL: converted=$converted"
    }
    if (convertSafe(FailureResultImpl(null)) != null || convertSafe(null) != null) {
        return "FAIL: safe-null"
    }

    return "OK"
}

fun box(): String = exerciseProjections()
