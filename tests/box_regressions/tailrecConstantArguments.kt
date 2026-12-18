tailrec fun boxInt(n: Int, x: Any): Any =
    if (n <= 0) x else boxInt(n - 1, 999)

tailrec fun boxNullableInt(n: Int, x: Int?): Int? =
    if (n <= 0) x else boxNullableInt(n - 1, 42)

tailrec fun boxLong(n: Int, x: Any): Any =
    if (n <= 0) x else boxLong(n - 1, 123L)

tailrec fun boxBool(n: Int, x: Any): Any =
    if (n <= 0) x else boxBool(n - 1, true)

tailrec fun boxDouble(n: Int, x: Any): Any =
    if (n <= 0) x else boxDouble(n - 1, 1.5)

tailrec fun boxChar(n: Int, x: Any): Any =
    if (n <= 0) x else boxChar(n - 1, 'a')

tailrec fun boxUInt(n: Int, x: Any): Any =
    if (n <= 0) x else boxUInt(n - 1, 7u)

tailrec fun boxDefault(n: Int, x: Any = 999, y: Any = x): Any =
    if (n <= 0) y else boxDefault(n - 1)

tailrec fun boxReversed(x: Any, n: Int): Any =
    if (n <= 0) x else boxReversed(999, n - 1)

tailrec fun whenStep(counter: Int, d: Any): Int =
    when (counter) {
        0 -> 0
        5 -> whenStep(counter - 1, 999)
        else -> when (d) {
            is String -> whenStep(counter - 1, "s")
            is Number -> whenStep(counter, "n")
            else -> throw IllegalStateException()
        }
    }

fun box(): String {
    if (boxInt(3, 0) != 999) return "FAIL boxInt"
    if (boxNullableInt(3, 0) != 42) return "FAIL boxNullableInt"
    if (boxLong(3, 0) != 123L) return "FAIL boxLong"
    if (boxBool(3, false) != true) return "FAIL boxBool"
    if (boxDouble(3, 0.0) != 1.5) return "FAIL boxDouble"
    if (boxChar(3, 'z') != 'a') return "FAIL boxChar"
    if (boxUInt(3, 0u) != 7u) return "FAIL boxUInt"
    if (boxDefault(3) != 999) return "FAIL boxDefault"
    if (boxReversed(0, 3) != 999) return "FAIL boxReversed"
    if (whenStep(10, "start") != 0) return "FAIL whenStep"
    return "OK"
}
