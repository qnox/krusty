// WITH_STDLIB

typealias BigFn = (
    Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
    Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
    Int, Int, Int, Int
) -> Int

fun callMulti(f: BigFn): Int =
    f(
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
        11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
        21, 22, 23, 24
    )

fun getFn(f: BigFn): BigFn = f

fun callChained(f: BigFn): Int =
    getFn(f)
        .invoke(
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
            11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
            21, 22, 23, 24
        )

fun callWithMixedLines(f: BigFn): Int = f(
    1,
    2, 3, 4, 5, 6, 7, 8, 9, 10,
    11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
    21, 22, 23,
    24
)

fun sum24(
    a1: Int, a2: Int, a3: Int, a4: Int, a5: Int, a6: Int, a7: Int, a8: Int,
    a9: Int, a10: Int, a11: Int, a12: Int, a13: Int, a14: Int, a15: Int, a16: Int,
    a17: Int, a18: Int, a19: Int, a20: Int, a21: Int, a22: Int, a23: Int, a24: Int
): Int = a1 + a24

fun box(): String {
    val total = callMulti(::sum24) + callChained(::sum24) + callWithMixedLines(::sum24)
    return if (total == 75) "OK" else "FAIL: $total"
}
