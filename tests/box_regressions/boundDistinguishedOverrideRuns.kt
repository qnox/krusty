open class ShapeA
open class ShapeB
open class Painter {
open fun <T : ShapeA> apply(shape: T): Int = 1
open fun <T : ShapeB> apply(shape: T): Int = 2
}
class Brush : Painter() {
override fun <T : ShapeB> apply(shape: T): Int = 3
}
fun box(): String {
val brush: Painter = Brush()
val total = brush.apply(ShapeA()) + brush.apply(ShapeB())
return if (total == 4) "OK" else "fail: " + total
}
