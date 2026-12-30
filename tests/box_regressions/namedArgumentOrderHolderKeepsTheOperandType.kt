interface Shape { fun name(): String }
class Circle(val r: Int) : Shape { override fun name() = "Circle" }
class Square(val s: Int) : Shape { override fun name() = "Square" }

fun measure(id: Long, shape: Shape, label: String, scale: Int = 1): String = "$id:$label:${shape.name()}:$scale"

fun order(): Long = 7L

fun box(): String {
    if (measure(shape = Circle(1), id = order(), label = "a") != "7:a:Circle:1") return "named"
    if (measure(label = "b", shape = Square(2), id = order()) != "7:b:Square:1") return "reordered"
    if (measure(order(), label = "c", shape = Circle(3)) != "7:c:Circle:1") return "mixed"
    if (measure(scale = 5, shape = Square(4), label = "d", id = order()) != "7:d:Square:5") return "default"
    return "OK"
}
