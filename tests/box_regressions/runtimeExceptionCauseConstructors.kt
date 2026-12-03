// The stdlib declares four constructors on `Throwable` and each runtime exception: `()`,
// `(message)`, `(cause)` and `(message, cause)`. A lone cause delegates with
// `cause?.toString()` as the message, dispatched through the cause's own `toString`, so a cause
// whose class overrides it renders that way; a null cause leaves the message null. A class
// extending a runtime exception delegates to the same constructors.
private var evaluated = ""

fun mark(step: String) {
    evaluated += step
}

fun cause(step: String, message: String): Throwable {
    mark(step)
    return IllegalStateException(message)
}

fun message(step: String, text: String): String {
    mark(step)
    return text
}

class Described : RuntimeException("hidden") {
    override fun toString(): String = "described failure"
}

class Wrapped(cause: Throwable?) : IllegalArgumentException(cause)

class Explained(text: String, cause: Throwable) : Exception(text, cause)

fun box(): String {
    val root = cause("a", "boom")
    val wrapped = IllegalArgumentException(root)
    if (wrapped.cause !== root) return "lost cause"
    if (wrapped.message != root.toString()) return "message ${wrapped.message}"

    val explained = RuntimeException(message("b", "context"), cause("c", "inner"))
    if (explained.message != "context") return "explained message ${explained.message}"
    if (explained.cause?.message != "inner") return "explained cause ${explained.cause}"

    val absent: Throwable? = null
    val empty = Exception(absent)
    if (empty.message != null || empty.cause != null) return "invented ${empty.message}"

    val described = IllegalStateException(Described())
    if (described.message != "described failure") return "described ${described.message}"

    val thrown = try {
        throw UnsupportedOperationException("outer", ArithmeticException("inner"))
    } catch (e: UnsupportedOperationException) {
        e
    }
    if (thrown.cause !is ArithmeticException) return "caught cause ${thrown.cause}"

    val subclass = Wrapped(root)
    if (subclass.cause !== root || subclass.message != root.toString()) return "subclass ${subclass.message}"
    val nullSubclass = Wrapped(null)
    if (nullSubclass.message != null || nullSubclass.cause != null) return "null subclass"
    val explainedSubclass = Explained("why", root)
    if (explainedSubclass.message != "why" || explainedSubclass.cause !== root) return "explained subclass"

    if (evaluated != "abc") return "evaluated $evaluated"
    return "OK"
}
