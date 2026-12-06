// A library's classes call a member they inherit from a runtime class through `super`: an
// exception's `toString`, also through a library exception class that inherits it, and `Any`'s
// `toString`, `equals` and `hashCode`. A program linked
// against the library's KLIB runs each override as the library wrote it. The inherited
// `toString` names the receiver's own class, also when a subclass inherits the override.
// MODULE: lib
// FILE: Library.kt
package fixture

import kotlin.coroutines.cancellation.CancellationException

class Tagged(val tag: String) : IllegalStateException("tagged") {
    override fun toString(): String = super.toString() + "; tag=" + tag
}

open class Labeled(message: String) : IllegalArgumentException(message) {
    override fun toString(): String = "(" + super.toString() + ")"
}

class Relabeled : Labeled("again")

class Cancelled(val tag: String) : CancellationException("cancelled") {
    override fun toString(): String = super.toString() + "; tag=" + tag
    override fun equals(other: Any?): Boolean = super.equals(other)
    override fun hashCode(): Int = super.hashCode()
}

class Shown {
    override fun toString(): String = "<" + super.toString() + ">"
}

open class Plain {
    override fun toString(): String = "plain"
}

class Wrapping(val inner: Int) : Plain() {
    override fun toString(): String = super.toString() + "#" + inner
    override fun equals(other: Any?): Boolean = other is Wrapping && other.inner == inner
    override fun hashCode(): Int = inner
}

class Identity {
    override fun equals(other: Any?): Boolean = super.equals(other)
    override fun hashCode(): Int = super.hashCode()
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val tagged = Tagged("job")
    val text = tagged.toString()
    // Each platform names the class its own way (`fixture.Tagged` on the JVM, Native and
    // wasm-js, `Tagged` on wasm-wasi); the rest is the library's override.
    if (!text.endsWith("Tagged: tagged; tag=job")) return text
    val labeled = Labeled("first").toString()
    if (!labeled.startsWith("(") || !labeled.endsWith("Labeled: first)")) return labeled
    val relabeled = Relabeled().toString()
    if (!relabeled.startsWith("(") || !relabeled.endsWith("Relabeled: again)")) return relabeled
    val cancelled = Cancelled("job")
    val stopped = cancelled.toString()
    if (!stopped.endsWith("Cancelled: cancelled; tag=job")) return stopped
    if (cancelled != cancelled || cancelled == Cancelled("job")) return "cancelled equals"
    if (cancelled.hashCode() != cancelled.hashCode()) return "cancelled hash"
    val shown = Shown().toString()
    if (!shown.startsWith("<") || !shown.endsWith(">") || "Shown@" !in shown) return shown
    if (Wrapping(3).toString() != "plain#3") return Wrapping(3).toString()
    if (Wrapping(3) != Wrapping(3)) return "equals"
    val identity = Identity()
    if (identity != identity || identity == Identity()) return "identity"
    if (identity.hashCode() != identity.hashCode()) return "hash"
    return "OK"
}
