class Tens : AbstractList<Int>() {
    override val size: Int = 3
    override fun get(index: Int): Int = index * 10
}

fun box(): String {
    val tens = Tens()
    if (tens.indexOf(20) != 2) return "Fail indexOf: ${tens.indexOf(20)}"
    if (tens.lastIndexOf(10) != 1) return "Fail lastIndexOf: ${tens.lastIndexOf(10)}"
    if (!tens.contains(0) || tens.contains(5)) return "Fail contains"
    if (tens.toString() != "[0, 10, 20]") return "Fail toString: $tens"
    return "OK"
}
