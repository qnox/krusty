// A library class's primary constructor takes parameters that are not properties: they seed the
// class's private state and its property initializers, and nothing else in the class reads them.
// A program linked against the library's KLIB constructs the class and observes that state.
// MODULE: lib
// FILE: Library.kt
package fixture

class Counter(start: Int, step: Int) {
    private var count = start
    private val stride = step * 2

    fun next(): Int {
        count = count + stride
        return count
    }
}

open class Greeter(greeting: String, val name: String) {
    val message: String = greeting + ", " + name
}

class Shouter(greeting: String, who: String) : Greeter(greeting, who) {
    val loud: String = message + "!"
}

class Mixed(first: Int, val second: Int, third: Int) {
    val total: Int = first + second + third
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val counter = Counter(10, 3)
    if (counter.next() != 16) return "first"
    if (counter.next() != 22) return "second"
    if (Counter(0, 1).next() != 2) return "fresh"
    val greeter = Greeter("hi", "bob")
    if (greeter.message != "hi, bob" || greeter.name != "bob") return "greeter"
    val shouter = Shouter("yo", "amy")
    if (shouter.loud != "yo, amy!" || shouter.name != "amy") return "shouter"
    val mixed = Mixed(1, 20, 300)
    if (mixed.total != 321 || mixed.second != 20) return "mixed"
    return "OK"
}
