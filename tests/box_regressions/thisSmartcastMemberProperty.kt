
open class Shape {
    class Circle : Shape() {
        val r = 3
    }

    fun describe(): Int {
        if (this is Circle) return r
        return -1
    }
}

fun box(): String {
    val c: Shape = Shape.Circle()
    return if (c.describe() == 3) "OK" else "FAIL: ${c.describe()}"
}
