// A multiline lambda literal passed as an operand to an inlined call, a reordered call or a
// tailrec step takes the enclosing call's line (matching PatchLambdaOffsetsLowering), while a
// lambda inside an inlined callee body keeps its own declaration position.
private fun call(f: () -> Int): Int = f()

private fun callPair(p: Pair<() -> Int, Int>): Int = p.first() + p.second

private fun callNamed(a: () -> Int, b: Int): Int = a() + b

private inline fun sameModuleNoInline(noinline f: () -> Int): Int = f()

private inline fun sameModulePair(p: Pair<() -> Int, Int>): Int = p.first() + p.second

private inline fun sameModuleReturnsLambda(x: Int): () -> Int = {
    x + 7
}

private object InlineClassModeHolder {
    inline fun inlineFun(x: Int): Int = {
        var acc = x
        acc += 3
        acc
    }.let { it() }
}

private fun testLetReceiver(x: Int): Int =
    {
        x + 1
    }.let { it() }

private fun testCtorInInline(x: Int): Int =
    sameModulePair(
        Pair(
            {
                x + 3
            },
            1
        )
    )

private fun testSameModuleNoInline(x: Int): Int =
    sameModuleNoInline(
        {
            x + 4
        }
    )

private fun testRunInner(x: Int): Int =
    call(
        run {
            {
                x + 5
            }
        }
    )

private fun testCalleeBodyLambda(x: Int): Int =
    call(sameModuleReturnsLambda(x))

private fun testNamedReordered(x: Int): Int =
    callNamed(
        b = 1,
        a = {
            x + 6
        }
    )

private fun testCtorNamedStandalone(x: Int): Pair<() -> Int, Int> =
    Pair(
        second = 2,
        first = {
            x + 8
        }
    )

private fun testCtorNamedInCall(x: Int): Int =
    callPair(
        Pair(
            second = 3,
            first = {
                x + 9
            }
        )
    )

private tailrec fun testTailrec(n: Int, f: () -> Int): Int =
    if (n == 0) f()
    else testTailrec(
        n - 1,
        {
            f() + 1
        }
    )

private fun testInlineClassMode(x: Int): Int =
    InlineClassModeHolder.inlineFun(x)

fun box(): String {
    if (testLetReceiver(10) != 11) return "fail1"
    if (testCtorInInline(10) != 14) return "fail2"
    if (testSameModuleNoInline(10) != 14) return "fail3"
    if (testRunInner(10) != 15) return "fail4"
    if (testCalleeBodyLambda(10) != 17) return "fail5"
    if (testNamedReordered(10) != 17) return "fail6"
    val pair = testCtorNamedStandalone(10)
    if (pair.first() + pair.second != 20) return "fail7"
    if (testCtorNamedInCall(10) != 22) return "fail8"
    if (testTailrec(3) { 10 } != 13) return "fail9"
    if (testInlineClassMode(10) != 13) return "fail10"
    return "OK"
}
