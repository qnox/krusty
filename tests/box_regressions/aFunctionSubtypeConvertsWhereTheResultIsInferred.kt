// A value whose class or bound implements a function type converts to a fun interface, also in a
// declaration whose own result type is inferred from that call.
class Length : (String) -> Int {
    override fun invoke(p1: String): Int = p1.length
}

interface Measure : (String) -> Int

fun interface Run {
    fun run(s: String): Int
}

fun interface Fn<T> {
    fun apply(value: T): Int
}

fun execute(run: Run) = run.run("ab")

fun <T> applied(value: T, fn: Fn<T>) = fn.apply(value)

fun ofClass(f: Length) = execute(f)

fun ofInterface(f: Measure) = execute(f)

fun <T : Length> ofBound(f: T) = execute(f)

fun generic(f: Length) = applied("abc", f)

fun box(): String {
    if (ofClass(Length()) != 2) return "class"
    if (ofInterface(object : Measure {
            override fun invoke(p1: String): Int = p1.length + 1
        }) != 3) return "interface"
    if (ofBound(Length()) != 2) return "bound"
    if (generic(Length()) != 3) return "generic"
    return "OK"
}
