// MODULE: library
// FILE: library.kt
package combinators

interface Parser<out T>
class Tuple2<out A, out B>(val first: A, val second: B) {
    operator fun component1() = first
    operator fun component2() = second
}
class Tuple3<out A, out B, out C>(val first: A, val second: B, val third: C) {
    operator fun component1() = first
    operator fun component2() = second
    operator fun component3() = third
}
class Joined<out R>(val parts: List<Any?>) : Parser<R>
class Token(val text: String) : Parser<String>

infix fun <A, B> Parser<A>.and(other: Parser<B>): Joined<Tuple2<A, B>> = Joined(listOf(this, other))

// FILE: joined.kt
package combinators

infix fun <A, B> Joined<A>.and(other: Parser<B>): Joined<Tuple2<A, B>> = Joined(parts + other)

// FILE: pair.kt
package combinators

infix fun <A, B, C> Joined<Tuple2<A, B>>.and(other: Parser<C>): Joined<Tuple3<A, B, C>> =
    Joined(parts + other)

// MODULE: main(library)
// FILE: main.kt
import combinators.*

val first = Token("O")
val second = Token("K")
val third = Token("!")

val chain = first and second and third

fun box(): String {
    val (a, b, c) = Tuple3(1, "x", 2.0)
    if (a != 1 || b != "x" || c != 2.0) return "tuple"
    val parts: List<Any?> = chain.parts
    if (parts.size != 3) return "parts"
    val typed: Joined<Tuple3<String, String, String>> = chain
    return if (typed.parts.size == 3) "OK" else "typed"
}
