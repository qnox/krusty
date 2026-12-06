// LANGUAGE: +CompanionBlocksAndExtensions
// A companion extension property owns static storage on the classifier it extends, so `@Volatile`
// annotates that storage like any other property's. `@Volatile` is an optional expectation, which
// kotlinc accepts outside the JVM only in common sources, so the declarations live in a common
// fragment of the module.
// MODULE: common
// FILE: Counter.kt
package counters

import kotlin.concurrent.Volatile

class Extended

companion @Volatile var Extended.counter: Long = 1L

fun bump(): Long {
    Extended.counter += 4L
    return Extended.counter
}

// MODULE: main()()(common)
// FILE: Main.kt
import counters.*

fun box(): String {
    if (bump() != 5L) return "FAIL extension: ${bump()}"
    return "OK"
}
