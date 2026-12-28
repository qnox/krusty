// WITH_STDLIB

private class BoxPair(val tag: String, val chars: CharArray)

private inline fun runBlock(f: () -> Int): Int = f()

private fun combine(a: String, b: Int, c: CharArray): Int = a.length + b + c.size

private fun stringMatrix(): Array<Array<String>> =
    Array(3) { i -> Array(3) { j -> "$i-$j" } }

private fun loopInCallArgs(n: Int): Int {
    val a = combine(
        "123",
        if (n > 0) {
            var i = 0
            while (i < n) i++
            i
        } else {
            0
        },
        CharArray(5) { '1' }
    )
    val b = combine(
        "ab",
        if (n > 0) {
            var i = 0
            do {
                i++
            } while (i < n)
            i
        } else {
            0
        },
        CharArray(0)
    )
    val c = combine(
        "x",
        if (n > 0) {
            var s = 0
            for (i in 0 until n) s += i
            s
        } else {
            0
        },
        CharArray(0)
    )
    val d = combine(
        "w",
        if (n > 0) {
            var i = 0
            while (false) {
                i++
            }
            i
        } else {
            0
        },
        CharArray(0)
    )
    return a + b + c + d
}

private fun sequentialAndBreakLoops(n: Int): Int {
    var r = 0
    outer@ while (r < n) {
        r += combine(
            "s",
            if (n > 0) {
                var i = 0
                while (i < n) {
                    if (i == 2) break@outer
                    i++
                }
                i
            } else {
                0
            },
            CharArray(0)
        )
    }
    val twoLoops = combine(
        "123",
        if (n > 0) {
            var i = 0
            while (i < n) i++
            while (i > 0) i--
            i
        } else {
            0
        },
        CharArray(0)
    )
    return r + twoLoops
}

private fun infiniteLoops(n: Int): Long {
    fun pairLong(a: Long, b: Int): Long = a + b
    val s = pairLong(
        1L,
        if (n > 0) {
            var i = 0
            while (true) {
                if (i == n) return 42L
                i++
            }
            @Suppress("UNREACHABLE_CODE") 0
        } else {
            0
        }
    )
    return combine(
        "123",
        if (n == 0) {
            var i = 0
            while (true) {
                if (i == 1) return s + 10L
                i++
            }
            @Suppress("UNREACHABLE_CODE") 0
        } else {
            0
        },
        CharArray(0)
    ).toLong() + s
}

private fun inlineAndCtorLoops(): Int {
    val pair = BoxPair("123", CharArray(5) { '1' })
    val inlined = runBlock {
        "123".indexOfAny(CharArray(10) { '1' })
    }
    return pair.tag.length + pair.chars.size + inlined
}

fun box(): String {
    val idx = "123".indexOfAny(CharArray(10) { '1' })
    if (idx != 0) return "fail idx: $idx"
    val matrix = stringMatrix()
    if (matrix[1][2] != "1-2") return "fail matrix: ${matrix[1][2]}"
    if (loopInCallArgs(3) != 21) return "fail args: ${loopInCallArgs(3)}"
    if (sequentialAndBreakLoops(3) != 3) return "fail seq: ${sequentialAndBreakLoops(3)}"
    if (infiniteLoops(1) != 42L) return "fail inf1: ${infiniteLoops(1)}"
    if (infiniteLoops(0) != 11L) return "fail inf0: ${infiniteLoops(0)}"
    if (inlineAndCtorLoops() != 8) return "fail inline: ${inlineAndCtorLoops()}"
    return "OK"
}
