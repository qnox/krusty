// A function type delegated to a value of a class that declares `invoke` itself forwards to that
// class's own `invoke`.
object E : (Int) -> Int {
    override fun invoke(p1: Int): Int = p1 + 1
}

val doubling = object : (Int) -> Int by E {}

class Wrapper(e: E) : (Int) -> Int by e

fun box(): String {
    if (doubling(1) != 2) return "object expression"
    if (Wrapper(E)(2) != 3) return "class"
    return "OK"
}
