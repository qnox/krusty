// A value whose class or bound implements a function type converts to a fun interface, also in a
// declaration whose own result type is inferred from that call.
class Length : (String) -> Int {
    override fun invoke(p1: String): Int = p1.length
}

interface Measure : (String) -> Int

class Both : (String) -> Int, () -> Int {
    override fun invoke(p1: String): Int = p1.length + 2
    override fun invoke(): Int = 7
}

fun interface Run {
    fun run(s: String): Int
}

fun interface Fn<T> {
    fun apply(value: T): Int
}

fun execute(run: Run) = run.run("ab")

fun interface Supply {
    fun supply(): Int
}

fun supplied(supply: Supply) = supply.supply()

fun <T> applied(value: T, fn: Fn<T>) = fn.apply(value)

fun ofClass(f: Length) = execute(f)

fun ofInterface(f: Measure) = execute(f)

fun <T : Length> ofBound(f: T) = execute(f)

fun generic(f: Length) = applied("abc", f)

fun ofSecond(f: Both) = supplied(f)

fun box(): String {
    if (ofClass(Length()) != 2) return "class"
    if (ofInterface(object : Measure {
            override fun invoke(p1: String): Int = p1.length + 1
        }) != 3) return "interface"
    if (ofBound(Length()) != 2) return "bound"
    if (generic(Length()) != 3) return "generic"
    if (ofSecond(Both()) != 7) return "second function type"
    return "OK"
}
