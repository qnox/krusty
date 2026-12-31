// MODULE: lib
// FILE: Doubler.kt
package fixture.objectfunction

fun apply(function: (Int) -> Int): Int = function(21)

fun applied(): Int = apply(
    object : (Int) -> Int {
        override fun invoke(p1: Int): Int = p1 * 2
    }
)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.objectfunction

fun box(): String {
    if (applied() != 42) return "library"
    return "OK"
}
