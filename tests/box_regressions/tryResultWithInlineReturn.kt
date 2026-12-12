inline fun <T> myRun(block: () -> T): T = block()

fun testNestedInline(c: Boolean, fail: Boolean): String {
    return myRun {
        try {
            if (c) return@myRun "early"
            if (fail) throw IllegalStateException()
            "ok"
        } catch (e: Exception) {
            "err"
        }
    }
}

fun testDivergingBodyTwoCatches(c: Boolean, mode: Int): String {
    return myRun {
        try {
            if (c) return@myRun "early"
            if (mode == 0) throw IllegalArgumentException() else throw IllegalStateException()
        } catch (e: IllegalArgumentException) {
            "iae"
        } catch (e: Exception) {
            "other"
        }
    }
}

fun box(): String {
    val a = testNestedInline(true, false) + ":" + testNestedInline(false, false) + ":" + testNestedInline(false, true)
    val b = testDivergingBodyTwoCatches(true, 0) + ":" + testDivergingBodyTwoCatches(false, 0) + ":" + testDivergingBodyTwoCatches(false, 1)
    return if (a == "early:ok:err" && b == "early:iae:other") "OK" else "$a|$b"
}
