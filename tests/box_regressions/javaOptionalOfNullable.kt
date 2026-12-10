// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util.Optional` is a JDK class.

import java.util.Optional

fun box(): String {
    val value: String? = "OK"
    val present: Optional<String> = Optional.ofNullable(value)
    val missing: Optional<String> = Optional.ofNullable(null)
    return if (present.isPresent && !missing.isPresent) "OK" else "fail"
}
