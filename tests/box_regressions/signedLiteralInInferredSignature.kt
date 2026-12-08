private class Point(val x: Long, val y: Long)
private val points = listOf(Point(0, 0), Point(-1, -2), Point(+3, +4))

private fun pointValues(): List<Point> = points
private fun offset(value: Short): Short = value
private val inferredOffset = offset(-2)
private val plusOffset = offset(+2)

fun box(): String {
    val point = pointValues()[1]
    if (point.x != -1L || point.y != -2L) return "negative constructor arguments"
    if (inferredOffset.toInt() != -2) return "negative function argument"
    val plusPoint = pointValues()[2]
    if (plusPoint.x != 3L || plusPoint.y != 4L) return "plus constructor arguments"
    if (plusOffset.toInt() != 2) return "plus function argument"
    return "OK"
}
