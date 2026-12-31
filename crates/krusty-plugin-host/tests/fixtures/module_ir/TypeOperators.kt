package types

interface Shape

class Circle : Shape {
    val radius: Int = 1
}

fun isCircle(shape: Shape): Boolean = shape is Circle

fun notCircle(value: Any?): Boolean = value !is Circle

fun cast(shape: Shape): Circle = shape as Circle

fun safeCast(value: Any?): String? = value as? String

fun nullableCast(value: Any?): String? = value as String?

fun smart(value: Any): Int = if (value is String) value.length else 0

fun smartMember(shape: Shape): Int {
    if (shape !is Circle) return 0
    return shape.radius
}

fun matched(value: Any?): Int = when (value) {
    is String -> value.length
    !is Int -> 1
    null -> 2
    else -> value
}

fun argument(value: Any) {
    if (value is CharSequence) println(value.length)
}
