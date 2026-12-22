class Box(val x: Int, var y: String) {
fun internal(): Int = x
}
fun box(): String {
val b = Box(10, "a")
if (b.x != 10) return "f1"
if (b.internal() != 10) return "f2"
b.y = "z"
if (b.y != "z") return "f3"
return "OK"
}
