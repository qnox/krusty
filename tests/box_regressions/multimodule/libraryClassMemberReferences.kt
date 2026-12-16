// A library class's members return lambdas and unbound references to its own members, one on the
// star-projected generic class. A program linked against the library's KLIB runs each body as the
// library wrote it.
// MODULE: lib
// FILE: Library.kt
package fixture

class Counter(val start: Int) {
    fun bump(by: Int): Int = start + by

    fun adder(by: Int): (Int) -> Int = { value -> value + by }

    fun bumper(): (Counter, Int) -> Int = Counter::bump
}

class Box<E>(val value: Int) {
    fun scaled(factor: Int): Int = value * factor

    fun scaler(): (Box<*>, Int) -> Int = Box<*>::scaled

    fun total(): Int = value

    fun totaler(): (Box<*>) -> Int = Box<*>::total
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (Counter(10).adder(5)(1) != 6) return "adder"
    if (Counter(10).bumper()(Counter(20), 3) != 23) return "bumper"
    if (Box<String>(4).scaler()(Box<Int>(6), 7) != 42) return "scaler"
    if (Box<String>(4).totaler()(Box<Int>(9)) != 9) return "totaler"
    return "OK"
}
