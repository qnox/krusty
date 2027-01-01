// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: the lambda is converted to a Java functional interface, and the order of its inlined call's operands is the JVM backend's.

// A lambda converted to a Java functional interface over a type variable has an erased parameter,
// which its body reads through a cast to the declared type. kotlinc keeps that cast node even where
// the consumer takes the erased type, so `println(value)` evaluates the parameter before the
// inlined call's receiver instead of reading it as a plain local.
import java.util.Optional

fun printed(value: Optional<String>): Optional<String> =
    value.flatMap { text ->
        println(text)
        Optional.empty()
    }

fun box(): String {
    if (printed(Optional.of("x")).isPresent) return "Fail"
    return "OK"
}
