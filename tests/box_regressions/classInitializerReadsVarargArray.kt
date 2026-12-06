private class Parts<T>(vararg parts: T) {
    val first = parts[0]
    val count: Int

    init {
        count = parts.size
    }
}

private enum class Digits(vararg digits: Int) {
    ONE(1);

    val sum = digits.sum()
}

fun box(): String {
    val parts = Parts("O", "K")
    if (parts.count != 2 || Digits.ONE.sum != 1) return "FAIL"
    return parts.first + "K"
}
