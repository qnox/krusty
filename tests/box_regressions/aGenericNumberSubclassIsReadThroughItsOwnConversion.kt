// JVM_PLATFORM_BEHAVIOR: GenericNumberAssertionChecksExactWrapper
class Seven : Number() {
    override fun toByte() = 7.toByte()
    override fun toShort() = 7.toShort()
    override fun toInt() = 7
    override fun toLong() = 7L
    override fun toFloat() = 7f
    override fun toDouble() = 7.0
}

@Suppress("UNCHECKED_CAST")
fun <T> seven() = Seven() as T

fun box(): String {
    val i: Int = seven()!!
    val l: Long = seven()!!
    val d: Double = seven()!!
    return if (i == 7 && l == 7L && d == 7.0) "OK" else "fail: $i $l $d"
}
