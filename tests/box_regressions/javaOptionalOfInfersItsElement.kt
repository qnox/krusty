// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util.Optional` is a JDK class whose `of` takes an enhanced `T & Any`.

import java.util.Optional

class Scope<T>(val body: () -> T)

fun <T> every(body: () -> T) = Scope(body)

fun box(): String {
    val direct = Optional.of("O")
    val asString: Optional<String> = direct
    val recorded = every { Optional.of("K") }
    val fromLambda: Optional<String> = recorded.body()
    return asString.get() + fromLambda.get()
}
