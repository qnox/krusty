// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

class Box<T>(val value: T) {
    fun bar(x: T): T = x
}

class Bounded<T : CharSequence> {
    fun bar(x: T): T = x
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.Bounded
import fixture.Box

fun box(): String {
    val reference = Box<*>::bar
    val boundedReference = Bounded<*>::bar
    if (reference == null || boundedReference == null) return "FAIL reference"
    return "OK"
}
