// WITH_STDLIB
// MODULE: lib
// FILE: Producer.kt
package fixture.inlinesharedfield

private inline fun twice(step: () -> Unit) {
    step()
    step()
}

fun accumulate(seed: Int): Int {
    var total = seed
    val updater = object {
        fun update() {
            twice { total += 3 }
        }
    }
    updater.update()
    return total
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.inlinesharedfield.accumulate

fun box(): String {
    check(accumulate(1) == 7)
    check(accumulate(-9) == -3)
    return "OK"
}
