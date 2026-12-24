// WITH_STDLIB
data class Floats(val floats: FloatArray, val doubles: DoubleArray)

fun box(): String {
    val sb = StringBuilder()
    sb.append(true).append(1.toByte()).append(2.toShort()).append(3).append(4L)
    sb.append(1.5f).append(2.25).append('x').append("s")
    if (sb.toString() != "true1234" + "1.52.25xs") return "fail: ${sb}"
    val d = Floats(floatArrayOf(1.5f, 2f), doubleArrayOf(0.5, 3.0))
    val rendered = d.toString()
    if (rendered != "Floats(floats=[1.5, 2.0], doubles=[0.5, 3.0])") return "fail: $rendered"
    return "OK"
}
