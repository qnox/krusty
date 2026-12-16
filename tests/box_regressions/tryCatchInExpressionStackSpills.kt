class PairHolder(val first: Int, val second: Int)

fun multiArg(b: Byte, s: String, i: Int, d: Double, l: Long): String = "$b:$s:$i:$d:$l"

fun concatCatch(): String =
    "O" + try {
        throw RuntimeException("oops")
    } catch (e: Exception) {
        "K"
    }

fun concatFinally(): String =
    "O" + try {
        "K"
    } finally {
        "ignored"
    }

fun concatAfterTry(): String =
    "" + try {
        "O"
    } catch (e: Exception) {
        "1"
    } + try {
        throw RuntimeException("oops")
    } catch (e: Exception) {
        "K"
    }

fun nestedTryConcat(): String =
    "O" + try {
        try {
            "K"
        } catch (e: IllegalStateException) {
            "1"
        }
    } catch (e: Exception) {
        "2"
    }

fun nestedTryInCatch(): String =
    "O" + try {
        throw RuntimeException("oops")
    } catch (e: Exception) {
        try {
            "K"
        } catch (nested: Exception) {
            "2"
        }
    }

fun idiv(a: Int, b: Int): Int =
    if (b == 0) throw IllegalArgumentException("zero") else a / b

fun loopBreakContinue(): Int {
    var sum = 0
    var i = 2
    while (i > -5) {
        sum += try {
            idiv(10, i)
        } catch (e: Exception) {
            break
        }
        i--
    }
    for (j in -2..2) {
        sum += try {
            idiv(10, j)
        } catch (e: Exception) {
            continue
        }
    }
    return sum
}

fun constructorArg(): PairHolder =
    PairHolder(1, try { 2 } catch (e: Exception) { 3 })

fun zap(s: String) = s

fun cleanup() {}

inline fun tryZap(s: String, fn: (String) -> String) =
    fn(try { zap(s) } catch (e: Exception) { "" })

inline fun inlineThrows() {
    try {
        throw RuntimeException("inner")
    } finally {
        cleanup()
    }
}

fun inlineTryInStringConcat(): String =
    "" + try {
        inlineThrows()
        "3"
    } catch (e: Exception) {
        "K"
    } finally {
        cleanup()
    }

fun box(): String {
    if (concatCatch() != "OK") return "concatCatch"
    if (concatFinally() != "OK") return "concatFinally"
    if (concatAfterTry() != "OK") return "concatAfterTry"
    if (nestedTryConcat() != "OK") return "nestedTryConcat"
    if (nestedTryInCatch() != "OK") return "nestedTryInCatch"
    val callResult = multiArg(1, "s", 2, 3.0, try { 4L } catch (e: Exception) { 5L })
    if (callResult != "1:s:2:3.0:4") return "multiArg:$callResult"
    val loopResult = loopBreakContinue()
    if (loopResult != 15) return "loop:$loopResult"
    val pair = constructorArg()
    if (pair.first != 1 || pair.second != 2) return "ctor"
    if (tryZap("OK") { it } != "OK") return "tryZap"
    if (inlineTryInStringConcat() != "K") return "inlineTryConcat"
    return "OK"
}
