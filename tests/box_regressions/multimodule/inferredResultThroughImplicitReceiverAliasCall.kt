// MODULE: lib
package lib

class Pair4<S, T, A, B>(val first: A)

typealias Lens<S, A> = Pair4<S, S, A, A>
typealias Fixed = Pair4<String, String, String, String>

class Focus

abstract class Base {
    protected fun <A> lens(value: A): Lens<Focus, A> = Pair4(value)
    fun fixed(): Fixed = Pair4("O")
}

// MODULE: main(lib)
import lib.*

// Each inferred property is reached through a member of a dependency's class called through the
// implicit receiver, whose declaration spelled its result through a typealias: kotlinc records that
// alias as the property type's abbreviation in `@Metadata`.
object Schema : Base() {
    val generic = lens("K")
    val closed = fixed()
}

fun box(): String = Schema.closed.first + Schema.generic.first
