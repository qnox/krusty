// MODULE: lib
// FILE: Doubler.kt
package fixture.functionvalue

class Doubler : (Int) -> Int {
    override fun invoke(p1: Int): Int = p1 * 2
}

fun apply(function: (Int) -> Int): Int = function(21)

fun applied(): Int = apply(Doubler())

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.functionvalue

fun box(): String {
    if (applied() != 42) return "library"
    if (apply(Doubler()) != 42) return "consumer"
    return "OK"
}
