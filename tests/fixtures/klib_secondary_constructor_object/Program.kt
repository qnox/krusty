// MODULE: library
// FILE: Producer.kt
package fixture.secondaryconstructor

internal class Address(val value: Int) {
    companion object {
        private val primary = intArrayOf(17)
    }

    constructor() : this(primary[0])
}

fun read(): Int = Address().value

// MODULE: main(library)
// FILE: Consumer.kt
import fixture.secondaryconstructor.read

fun box(): String =
    if (read() == 17) "OK" else "unexpected secondary-constructor result"
