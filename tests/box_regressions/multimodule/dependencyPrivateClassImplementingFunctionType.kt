// MODULE: lib
// FILE: Doubler.kt
package fixture.privatefunction

private class Doubler : (Int) -> Int {
    override fun invoke(p1: Int): Int = p1 * 2
}

fun apply(function: (Int) -> Int): Int = function(21)

fun applied(): Int = apply(Doubler())

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.privatefunction

fun box(): String {
    if (applied() != 42) return "library"
    return "OK"
}
