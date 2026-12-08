private class Point(val x: Long, val y: Long)
private val points = listOf(Point(0, 0), Point(-1, -2))

private fun pointValues(): List<Point> = points
private fun offset(value: Short): Short = value
private val inferredOffset = offset(-2)

fun box(): String {
    val point = pointValues()[1]
    if (point.x != -1L || point.y != -2L) return "negative constructor arguments"
    if (inferredOffset.toInt() != -2) return "negative function argument"
    return "OK"
}
