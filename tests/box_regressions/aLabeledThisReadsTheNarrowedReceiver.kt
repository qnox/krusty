// A proof about a receiver (`this@f != null`, `this != null`, `this@f is Circle`) narrows a later
// labeled read of that same receiver, including an outer receiver read from a receiver lambda.

open class Shape
class Circle(val r: Int) : Shape()
class Left(val v: String)
class Right(val v: Int)
fun Left?.plain(): Int = if (this@plain != null) this@plain.v.length else -1
fun Left?.bare(): Int = if (this != null) this@bare.v.length else -1
fun Left?.outer(inner: Right?): Int = inner.run {
    if (this@outer != null && this != null) this@outer.v.length + this.v else -1
}
fun Shape.radius(): Int = with("x") {
    if (this@radius is Circle) this@radius.r + length else -1
}
fun box(): String {
    val result = listOf(
        Left("ab").plain(), (null as Left?).plain(), Left("abc").bare(),
        Left("abcd").outer(Right(10)), Left("a").outer(null),
        Circle(5).radius(), Shape().radius(),
    )
    return if (result == listOf(2, -1, 3, 14, -1, 6, -1)) "OK" else "FAIL $result"
}
