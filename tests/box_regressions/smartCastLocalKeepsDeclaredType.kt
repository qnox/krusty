interface Shape

class Circle(val points: List<String>) : Shape

class Holder(val shape: Shape)

fun viaProperty(holder: Holder): Int {
    if (holder.shape is Circle) {
        val copy = holder.shape
        return copy.points.size
    }
    return -1
}

fun viaLocal(holder: Holder): Int {
    val shape = holder.shape
    if (shape is Circle) {
        val copy = shape
        return copy.points.size
    }
    return -1
}

fun box(): String {
    val circle = Holder(Circle(listOf("a", "b")))
    if (viaProperty(circle) != 2) return "Fail property"
    if (viaLocal(circle) != 2) return "Fail local"
    if (viaProperty(Holder(object : Shape {})) != -1) return "Fail property else"
    if (viaLocal(Holder(object : Shape {})) != -1) return "Fail local else"
    return "OK"
}
