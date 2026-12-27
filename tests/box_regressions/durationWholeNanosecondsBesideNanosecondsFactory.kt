import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds

// `Duration.inWholeNanoseconds` reads the value class's private `isInNanos` in one support unit, and
// `Long.nanoseconds` constructs through the companion, whose body reads the same private member from
// another class: each call needs the declaring class declared for it.
fun box(): String {
    println(Duration.ZERO.inWholeNanoseconds)
    println(3L.nanoseconds)
    return "OK"
}
