import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

sealed interface Shape {
    data class Circle(val name: String, val size: Int = 0) : Shape
    data class Square(val name: String, val size: Int = 0) : Shape
}

fun <T> runLambda(block: suspend () -> T): T {
    var outcome: Any? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it.getOrThrow() })
    @Suppress("UNCHECKED_CAST")
    return outcome as T
}

suspend fun renamed(name: String): String = "$name!"

// The result of a suspend body is the erased top, so no conversion to a consumer is written in the
// arms: each arm converts to the join, the declared `Shape`, from the class its copy returns.
suspend fun rename(shape: Shape): Shape =
    when (shape) {
        is Shape.Circle -> {
            shape.copy(name = renamed(shape.name))
        }

        is Shape.Square -> {
            shape.copy(name = renamed(shape.name))
        }
    }

fun box(): String {
    val circle = runLambda { rename(Shape.Circle("c")) }
    if (circle != Shape.Circle("c!")) return "fail circle: $circle"
    val square = runLambda { rename(Shape.Square("s", 2)) }
    if (square != Shape.Square("s!", 2)) return "fail square: $square"
    return "OK"
}
