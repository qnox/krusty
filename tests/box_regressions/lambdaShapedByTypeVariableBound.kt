fun <A : (Int, Int) -> Unit> take(first: A, second: A): (Int, String) -> Unit = { n, s -> first(n, s.length); second(n, n) }

var total = 0

fun box(): String {
    take({ a, b -> total += a + b }, { a, b -> total += a * b })(3, "four")
    return if (total == 16) "OK" else "fail: $total"
}
