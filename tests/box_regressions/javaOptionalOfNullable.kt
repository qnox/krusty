// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `Optional.ofNullable` of a nullable reference is `Optional<T>`. A `String?`
// and a bare `null` both satisfy `Optional<String>`, and `isPresent` reports which one held a value.

import java.util.Optional

fun box(): String {
    val value: String? = "OK"
    val present: Optional<String> = Optional.ofNullable(value)
    val missing: Optional<String> = Optional.ofNullable(null)
    return if (present.isPresent && !missing.isPresent) "OK" else "fail"
}
