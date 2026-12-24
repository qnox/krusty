// A fun interface extending a function type is implemented by a class whose method wears the
// interface's own shape and whose erased `FunctionN.invoke` reaches it by a bridge.
import kotlin.coroutines.*

fun interface IntMapper : (Int) -> Int

fun interface Mapper<T> : (T) -> T

interface Parent<T> {
    fun apply(x: T): T
}

fun interface Child : Parent<Int>

fun interface Suspending : suspend (Int) -> Int

fun wrap(f: (Int) -> Int) = IntMapper(f)

fun <T> wrapGeneric(f: (T) -> T) = Mapper<T>(f)

fun wrapChild(f: (Int) -> Int) = Child(f)

fun wrapSuspending(f: suspend (Int) -> Int) = Suspending(f)

fun box(): String {
    val mapper = wrap { it * 2 }
    if (mapper(3) != 6) return "IntMapper: ${mapper(3)}"
    @Suppress("UNCHECKED_CAST")
    val erased = mapper as Any as (Any?) -> Any?
    if (erased(4) != 8) return "erased IntMapper: ${erased(4)}"

    val literal = IntMapper { it + 1 }
    if (literal(1) != 2 || (literal as Any as (Any?) -> Any?)(1) != 2) return "literal"

    val generic = wrapGeneric<String> { it + "!" }
    if (generic("a") != "a!") return "Mapper: ${generic("a")}"

    val child = wrapChild { it + 10 }
    if (child.apply(1) != 11) return "Child: ${child.apply(1)}"
    val parent: Parent<Int> = child
    if (parent.apply(2) != 12) return "Child as Parent: ${parent.apply(2)}"

    val suspendDoubling: suspend (Int) -> Int = { x -> x * 2 }
    val doubling = wrapSuspending(suspendDoubling)
    var suspended = "unset"
    val asFunction: suspend (Int) -> Int = doubling
    val body: suspend () -> Unit = { suspended = asFunction(5).toString() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (suspended != "10") return "Suspending: $suspended"
    return "OK"
}
