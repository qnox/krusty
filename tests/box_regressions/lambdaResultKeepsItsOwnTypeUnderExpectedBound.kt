// A lambda result that the call's expected type only bounds keeps the body's own type: the
// lambda implementation returns the type it produces and the call's result is narrowed once.
interface Shape
class Circle(val radius: Int) : Shape
object Origin : Shape
sealed class Token {
    data object End : Token()
}

fun <T> produce(body: () -> T): T = body()

fun circle(): Shape = produce { Circle(2) }
fun origin(): Shape = produce { Origin }
fun end(): Token = produce { Token.End }
fun local(): Shape = produce {
    val made = Circle(3)
    made
}

fun box(): String {
    if ((circle() as Circle).radius != 2) return "Fail circle"
    if (origin() !== Origin) return "Fail origin"
    if (end() !== Token.End) return "Fail end"
    if ((local() as Circle).radius != 3) return "Fail local"
    return "OK"
}
