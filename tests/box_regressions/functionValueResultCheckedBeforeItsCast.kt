// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: `java.util.Optional` and `System.getProperty` are JDK declarations whose
// results are checked before kotlinc casts the erased value a function value returned.

import java.util.Optional
class Scope<T>(val body: () -> T)
fun <T> every(body: () -> T) = Scope(body)
fun local(): String {
    val f = { Optional.of("K") }
    val x: Optional<String> = f()
    return x.get()
}
fun parameter(f: () -> Optional<String>): String {
    val x: Optional<String> = f()
    return x.get()
}
fun platform(): String {
    val f = { System.getProperty("java.home") }
    val x: String = f()
    return x
}
fun member(): String {
    val s: String = every { System.getProperty("java.home") }.body()
    return s
}
fun box(): String {
    val direct = Optional.of("O")
    val asString: Optional<String> = direct
    val recorded = every { Optional.of("K") }
    val fromLambda: Optional<String> = recorded.body()
    platform(); member()
    val got = asString.get() + fromLambda.get() + local() + parameter { Optional.of("!") }
    return if (got == "OKK!") "OK" else "fail: $got"
}
