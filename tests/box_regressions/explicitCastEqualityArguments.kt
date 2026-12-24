private fun equalToEight(value: Any?): Boolean = (value as Int) == 8

private fun takeInt(value: Int): Int = value

private fun passInt(value: Any?): Int = takeInt(value as Int)

fun box(): String {
    if (!equalToEight(8) || equalToEight(7)) return "explicit cast equality"
    if (passInt(8) != 8) return "explicit cast argument"
    return "OK"
}
