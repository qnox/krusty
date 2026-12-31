// A reference to a local function that captures two locals, written inside an inline lambda and
// passed on as a function value that the callee invokes once per index.
private fun total(count: Int, weightOf: (Int) -> Int): Int {
    var sum = 0
    for (index in 0..count - 1) sum += weightOf(index)
    return sum
}

private fun weigh(): String = run {
    val weights = intArrayOf(3, 4, 5)
    val scale = 2

    fun scaledWeight(index: Int) = weights[index] * scale

    val sum = total(weights.size, ::scaledWeight)
    if (sum == 24) "OK" else "Fail: $sum"
}

fun box(): String = weigh()
