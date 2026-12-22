fun withIf(n: Int): Int = with(n) { var s = 0; if (s == 0) { val t = 1; s += t }; s }

fun letIf(n: Int): Int = n.let { var s = 0; if (s == 0) { val t = 1; s += t }; s }

fun runIf(n: Int): Int = run { var s = n; if (s == 0) { val t = 1; s += t }; s }

fun withFor(xs: IntArray): Int = with(xs) { var s = 0; for (x in xs) { s += x }; s }

fun box(): String {
    val total = withIf(0) + letIf(0) + runIf(0) + withFor(intArrayOf(1, 2, 3))
    return if (total == 9) "OK" else "fail: $total"
}
