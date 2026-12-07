// A `super` call to `Any`'s members from source classes: directly on `Any`, through a source
// base that overrides them, through an exception base whose `toString` is the runtime's, and
// through a library exception class that inherits all three.
import kotlin.coroutines.cancellation.CancellationException

open class Base {
    override fun toString(): String = "base"
    override fun hashCode(): Int = 7
    override fun equals(other: Any?): Boolean = other is Base
}

class Derived : Base() {
    override fun toString(): String = super.toString() + "!"
    override fun hashCode(): Int = super.hashCode() + 1
    override fun equals(other: Any?): Boolean = super.equals(other) && other is Derived
}

class Direct {
    override fun toString(): String = "[" + super.toString() + "]"
    override fun hashCode(): Int = super.hashCode()
    override fun equals(other: Any?): Boolean = super.equals(other)
}

class Failure(message: String) : IllegalStateException(message) {
    override fun toString(): String = "<" + super.toString() + ">"
}

class Interrupted(message: String) : CancellationException(message) {
    override fun toString(): String = "<" + super.toString() + ">"
    override fun equals(other: Any?): Boolean = super.equals(other)
    override fun hashCode(): Int = super.hashCode()
}

fun box(): String {
    val derived = Derived()
    if (derived.toString() != "base!") return "toString: " + derived
    if (derived.hashCode() != 8) return "hashCode: " + derived.hashCode()
    if (derived != Derived() || derived.equals(Base())) return "equals"
    val direct = Direct()
    val text = direct.toString()
    if (!text.startsWith("[") || !text.endsWith("]") || "Direct" !in text) return "direct: " + text
    if (direct != direct || direct == Direct()) return "direct equals"
    if (direct.hashCode() != direct.hashCode()) return "direct hash"
    val failure = Failure("boom").toString()
    if (!failure.startsWith("<") || !failure.endsWith("Failure: boom>")) return "failure: " + failure
    val interrupted = Interrupted("stop")
    val stopped = interrupted.toString()
    if (!stopped.startsWith("<") || !stopped.endsWith("Interrupted: stop>")) return "interrupted: " + stopped
    if (interrupted != interrupted || interrupted == Interrupted("stop")) return "interrupted equals"
    if (interrupted.hashCode() != interrupted.hashCode()) return "interrupted hash"
    return "OK"
}
