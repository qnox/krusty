// MODULE: lib
// FILE: Doubler.kt
package fixture.inheritedfunction

open class Doubler : (Int) -> Int {
    override fun invoke(p1: Int): Int = p1 * 2
}

class Quadrupler : Doubler()

fun apply(function: (Int) -> Int): Int = function(21)

fun applied(): Int = apply(Quadrupler())

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.inheritedfunction

fun box(): String {
    if (applied() != 42) return "library"
    if (apply(Quadrupler()) != 42) return "consumer"
    return "OK"
}
