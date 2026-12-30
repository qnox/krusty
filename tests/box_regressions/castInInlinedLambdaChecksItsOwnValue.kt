// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
fun numbers(values: List<Any?>): List<Number> = values.map { it as Number }

fun doubles(values: Array<*>): List<Double> = values.map { (it as Number).toDouble() }

fun box(): String {
    if (numbers(listOf(1, 2.5)).size != 2) return "Fail map"
    if (doubles(arrayOf(1, 2)).sum() != 3.0) return "Fail array"
    try {
        numbers(listOf(1, null))
        return "Fail null"
    } catch (e: NullPointerException) {
        return "OK"
    }
}
