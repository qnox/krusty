interface Shape

class Circle(val radius: Int) : Shape

class Square(val side: Int) : Shape

fun make(size: Int): Shape = if (size % 2 == 0) Circle(size) else Square(size)

fun firstCircle(sizes: List<Int>): Shape {
    for (size in sizes) {
        val shape = make(size)
        if (shape is Circle) return shape
    }
    return Square(0)
}

fun asAny(size: Int): Any {
    val shape = make(size)
    if (shape is Circle) return shape
    return shape
}

fun orNull(size: Int): Shape? {
    val shape: Shape? = make(size)
    if (shape is Square) return shape
    return null
}

fun radiusOf(size: Int): Int {
    val shape = make(size)
    if (shape is Circle) return shape.radius
    return -1
}

fun box(): String {
    if ((firstCircle(listOf(1, 4)) as Circle).radius != 4) return "Fail first"
    if (asAny(2) !is Circle) return "Fail any"
    if ((orNull(3) as Square).side != 3) return "Fail null"
    if (orNull(2) != null) return "Fail none"
    if (radiusOf(6) != 6) return "Fail radius"
    return "OK"
}
