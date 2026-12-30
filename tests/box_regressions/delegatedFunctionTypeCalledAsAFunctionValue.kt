// A class implementing a function type by delegation is called through a value of that function
// type, which reaches the delegated `invoke` of the same object.
class Unary(g: (String) -> Unit) : Function1<String, Unit> by g

class Nullary(g: () -> Int) : Function0<Int> by g

class Binary(g: (Int, Long) -> Long) : Function2<Int, Long, Long> by g

class Generic<P, R>(g: (P) -> R) : Function1<P, R> by g

open class Base(val name: String)

class Derived(g: (Int) -> Int) : Base("derived"), Function1<Int, Int> by g

open class Inherited(g: (Char) -> String) : Function1<Char, String> by g

class Sub : Inherited({ "sub $it" })

fun box(): String {
    var seen = ""
    val tag = "t"
    val record: (String) -> Unit = { seen += tag + it }
    val unary: (String) -> Unit = Unary(record)
    unary("x")
    Unary(record).invoke("y")
    listOf("z").forEach(Unary(record))
    if (seen != "txtytz") return "unary: $seen"

    val offset = 40
    val nullary: () -> Int = Nullary { offset + 2 }
    if (nullary() != 42) return "nullary: ${nullary()}"

    val binary: (Int, Long) -> Long = Binary { a, b -> a + b + offset }
    if (binary(1, 2L) != 43L) return "binary: ${binary(1, 2L)}"

    val generic: (Int) -> String = Generic { it: Int -> tag + (it + offset) }
    if (generic(2) != "t42") return "generic: ${generic(2)}"

    val derived = Derived { it * offset }
    val asFunction: (Int) -> Int = derived
    if (asFunction(2) != 80 || derived.name != "derived") return "derived: ${asFunction(2)}"

    val inherited: (Char) -> String = Sub()
    return if (inherited('c') == "sub c") "OK" else "inherited: ${inherited('c')}"
}
