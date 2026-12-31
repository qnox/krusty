// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the lambdas are passed to Java functional interfaces (`java.util.Optional`),
// and a Java value reaches Kotlin as a flexible type, which only the JVM has.

@JvmInline
value class In(val n: Int) {
    fun p() = In(n + 1)
}

@JvmInline
value class Nu(val s: String?)

fun a1(): Int = java.util.Optional.of(In(3)).map { it.n + it.p().n }.get()

fun a2(): Int = java.util.Optional.of(In(3)).map { it.p() }.get().n

fun a3(): String = java.util.Optional.of(Nu("x")).map { it.s ?: "z" }.get()

fun typed(): Int = java.util.Optional.of(In(5)).map { x: In -> x.n }.get()

fun box(): String {
    if (a1() != 7) return "a1"
    if (a2() != 4) return "a2"
    if (a3() != "x") return "a3"
    if (typed() != 5) return "typed"
    return "OK"
}
