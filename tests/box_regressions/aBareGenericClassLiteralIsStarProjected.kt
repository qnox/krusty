// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// The declared `Class<H<*>>` accepts `H::class.java`, and `Holder::class.java` fills the
// `Class<Holder<*>>` parameter of a Java factory. `box` leaves `Holder` uninitialized: the check
// is that the factory call is typed as kotlinc types it.

import java.util.concurrent.atomic.AtomicReferenceFieldUpdater

class H<T>
class Bounded<T : CharSequence, U>
class Outer<T> { inner class Inner }

val declared: Class<H<*>> = H::class.java
val bounded: Class<Bounded<*, *>> = Bounded::class.java
val inner: Class<Outer<*>.Inner> = Outer.Inner::class.java

class Holder<T> {
    @Volatile private var s: String? = null

    companion object {
        val U: AtomicReferenceFieldUpdater<Holder<*>, String> =
            AtomicReferenceFieldUpdater.newUpdater(Holder::class.java, String::class.java, "s")
    }
}

fun box(): String {
    if (declared.simpleName != "H") return declared.simpleName
    if (bounded.simpleName != "Bounded") return bounded.simpleName
    if (inner.simpleName != "Inner") return inner.simpleName
    return "OK"
}
