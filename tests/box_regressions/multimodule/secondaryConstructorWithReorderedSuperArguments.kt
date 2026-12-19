// A library class whose secondary constructor passes named arguments to its superclass out of
// declaration order wraps the delegation in the temporaries that evaluate them. On Native the
// library body is lowered from the library's KLIB, which serializes that block.
// MODULE: lib
package lib

open class Base(val first: String, val second: Int)

fun render(text: String): String = text + "!"

fun twice(number: Int): Int = number * 2

class Derived : Base {
    constructor(text: String, number: Int) : super(second = twice(number), first = render(text))
}

// MODULE: main(lib)
import lib.Derived

fun box(): String {
    val derived = Derived("a", 3)
    return if (derived.first == "a!" && derived.second == 6) "OK" else "${derived.first}${derived.second}"
}
