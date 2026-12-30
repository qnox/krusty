// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the lambdas are passed to Java functional interfaces (`java.util.Optional`),
// and a Java value reaches Kotlin as a flexible type, which only the JVM has.

@JvmInline
value class Id(val value: String)

@JvmInline
value class In(val n: Int) {
    fun p() = In(n + 1)
}

@JvmInline
value class Nu(val s: String?)

fun use(id: Id): Int = id.value.length

fun usePlain(id: Id?): Int = id?.value?.length ?: -1

fun joined(): String = java.util.Optional.of(Id("abc")).map { it.value + it.value }.get()

fun passed(): Int = java.util.Optional.of(Id("abc")).map { use(it) }.get()

fun passedNullable(): Int = java.util.Optional.of(Id("abc")).map { usePlain(it) }.get()

fun described(): String = java.util.Optional.of(Id("abc")).map { id -> id.toString() }.get()

fun kept(): Boolean = java.util.Optional.of(Id("abc")).filter { it.value == "abc" }.isPresent

fun named(): Int = java.util.Optional.of(Id("abc")).map { x -> x.value.length + x.value.length }.orElse(0)

fun declared(o: java.util.Optional<Id>): String = o.map { it.value }.get()

fun a1(): Int = java.util.Optional.of(In(3)).map { it.n + it.p().n }.get()

fun a2(): Int = java.util.Optional.of(In(3)).map { it.p() }.get().n

fun a3(): String = java.util.Optional.of(Nu("x")).map { it.s ?: "z" }.get()

fun typed(): String = java.util.Optional.of(Id("abc")).map { x: Id -> x.value }.get()

fun box(): String {
    if (joined() != "abcabc") return "joined"
    if (passed() != 3) return "passed"
    if (passedNullable() != 3) return "passedNullable"
    if (described() != "Id(value=abc)") return "described"
    if (!kept()) return "kept"
    if (named() != 6) return "named"
    if (declared(java.util.Optional.of(Id("xyz"))) != "xyz") return "declared"
    if (a1() != 7) return "a1"
    if (a2() != 4) return "a2"
    if (a3() != "x") return "a3"
    if (typed() != "abc") return "typed"
    return "OK"
}
