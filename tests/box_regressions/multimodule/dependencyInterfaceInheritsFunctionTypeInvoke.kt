// MODULE: lib
// FILE: Lambda.kt
package fixture.interfacefunctiontypes

interface Lambda : (Int) -> Any?, (Int, Int) -> Any?

internal class LambdaImpl : Lambda {
    override fun invoke(p1: Int): Any? = p1 * 2
    override fun invoke(p1: Int, p2: Int): Any? = p1 + p2
}

fun lambda(): Lambda = LambdaImpl()

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.interfacefunctiontypes

fun applyOne(function: (Int) -> Any?): Any? = function(21)

fun applyTwo(function: (Int, Int) -> Any?): Any? = function(20, 22)

fun box(): String {
    if (applyOne(lambda()) != 42) return "one"
    if (applyTwo(lambda()) != 42) return "two"
    return "OK"
}
