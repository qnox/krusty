// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// A Kotlin `test(t: String)` and a Java `test(p0: T!)` applied to `String` share one override
// slot under the shared override rule. The single forwarder therefore overrides both, and its
// bridge `test(Object)` implements `Predicate`, as kotlinc writes it.

import java.util.function.Predicate

interface Check {
    fun test(t: String): Boolean
}

interface Both : Check, Predicate<String>

class Short : Both {
    override fun test(t: String): Boolean = t.length < 3
}

class Forwarding(both: Both) : Both by both

fun box(): String {
    val forwarding = Forwarding(Short())
    val check: Check = forwarding
    val predicate: Predicate<String> = forwarding
    return if (check.test("a") && !predicate.test("long")) "OK" else "fail"
}
