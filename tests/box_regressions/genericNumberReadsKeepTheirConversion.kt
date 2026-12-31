class Seven : Number() {
    override fun toByte() = 7.toByte()
    override fun toShort() = 7.toShort()
    override fun toInt() = 7
    override fun toLong() = 7L
    override fun toFloat() = 7f
    override fun toDouble() = 7.0
}

class Holder<T>(val value: T)

fun converted(value: Number) =
    "${value.toByte()} ${value.toShort()} ${value.toInt()} ${value.toLong()} " +
        "${value.toFloat().toInt()} ${value.toDouble().toInt()}"

fun box(): String {
    val int: Int = Holder(300).value
    val long: Long = Holder(4L).value
    val byte: Byte = Holder(5.toByte()).value
    val short: Short = Holder(6.toShort()).value
    if (int != 300 || long != 4L || byte != 5.toByte() || short != 6.toShort()) return "fail integers"
    val double: Double = Holder(2.5).value
    val float: Float = Holder(1.5f).value
    if (double != 2.5 || float != 1.5f) return "fail floating: $double $float"
    if (converted(300) != "44 300 300 300 300 300") return "fail int: ${converted(300)}"
    if (converted(70000L) != "112 4464 70000 70000 70000 70000") return "fail long: ${converted(70000L)}"
    if (converted(2.5) != "2 2 2 2 2 2") return "fail double: ${converted(2.5)}"
    if (converted(Seven()) != "7 7 7 7 7 7") return "fail program: ${converted(Seven())}"
    return "OK"
}
