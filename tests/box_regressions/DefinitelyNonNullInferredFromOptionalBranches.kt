// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: java.util.Optional is a JDK class
// An `if` whose branches are `Optional.of(p)` and `Optional.empty()` is checked against the
// expected `Optional<String>` of a generic infix parameter, so the inferred occurrence of the
// nullable-bounded `T` stays definitely non-null instead of reaching the checker as a bare `T`.
import java.util.Optional

class Scope<T>(val v: () -> T) {
    infix fun returns(x: T): String = x.toString()
}

fun <T> every(b: () -> T): Scope<T> = Scope(b)

fun req(p: String? = null): String =
    every { Optional.of("x") } returns
        if (p != null) Optional.of(p) else Optional.empty()

fun box(): String = if (req("a") == "Optional[a]" && req() == "Optional.empty") "OK" else "FAIL"
