// MODULE: lib
// FILE: Invoker.kt
package fixture.inheritedinvoke

interface IntFunction : (Int) -> Int

class Doubler : IntFunction {
    override fun invoke(p1: Int): Int = p1 * 2
}

fun invocationOf(function: IntFunction): (Int) -> Int = function::invoke

fun referenced(): Boolean = invocationOf(Doubler()) != null

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.inheritedinvoke

fun box(): String {
    if (!referenced()) return "reference"
    return "OK"
}
