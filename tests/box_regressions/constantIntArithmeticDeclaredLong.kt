// WITH_STDLIB
// Int arithmetic declared or wanted as Long folds at Int width, overflow included, and the
// result is widened.
annotation class Timeout(val ms: Long, vararg val more: Long)

const val minutes: Long = 5 * 60 * 1000
const val product: Long = 100000 * 100000
const val negated: Long = -(100000 * 100000)
const val shifted: Long = 1 shl 40
const val divided: Long = 100000 * 100000 / 10
const val wide: Long = 100000L * 100000

@Timeout(5 * 60 * 1000, 100000 * 100000, 2147483647 + 1, 1 shl 40, 7 and 3)
class Suite

fun box(): String {
    val all = "$minutes $product $negated $shifted $divided $wide"
    return if (all == "300000 1410065408 -1410065408 256 141006540 10000000000") "OK" else all
}
