// MODULE: lib
// FILE: Invoker.kt
package fixture.inheritedinvoke

interface IntFunction : (Int) -> Int

class Doubler : IntFunction {
    override fun invoke(p1: Int): Int = p1 * 2
}

fun invocationOf(function: IntFunction): (Int) -> Int = function::invoke

fun referenced(): Int = invocationOf(Doubler())(21)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.inheritedinvoke

fun box(): String {
    if (referenced() != 42) return "reference"
    return "OK"
}
