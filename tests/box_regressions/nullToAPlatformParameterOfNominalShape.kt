// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// Control: the same Java platform parameter over a NON-function type argument already admitted
// `null` before the normalization fix.

import java.util.concurrent.atomic.AtomicReference

fun box(): String {
    val ref = AtomicReference<String>()
    ref.set("x")
    ref.getAndSet(null)
    ref.set("OK")
    return ref.get()
}
