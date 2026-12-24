inline fun pickStr(block: () -> String): String = block()
inline fun pickCharSeq(block: () -> CharSequence): CharSequence = block()
inline fun pickInt(block: () -> Int): Int = block()

fun takeWhileInArray(text: String): String {
    when (text.takeWhile { it.isLetter() }) {
        in arrayOf("a") -> return "OK"
    }
    return "FAIL"
}

fun whenSubjectAndSecondLambda(xs: List<CharSequence>): String {
    return when (pickCharSeq { "hit" }) {
        is String -> pickStr { "OK" }
        in xs -> "in"
        else -> "other"
    }
}

fun compoundIndex(arr: IntArray): Int {
    arr[pickInt { 0 }] += pickInt { 5 }
    return arr[0]
}

fun box(): String {
    if (takeWhileInArray("a") != "OK") return "fail-takeWhile"
    if (whenSubjectAndSecondLambda(listOf("hit")) != "OK") return "fail-when"
    val arr = intArrayOf(3)
    if (compoundIndex(arr) != 8) return "fail-compound"
    return "OK"
}
