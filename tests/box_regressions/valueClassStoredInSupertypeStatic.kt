// A static declared as a supertype of the value class it holds keeps the box: a top-level `val`,
// `var` and private `val`, their later writes, and a companion's properties. So does a property of
// an object or a class written through its setter.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val x: Int)

interface Named {
    fun name(): String
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String) : Named {
    override fun name(): String = text
}

val top: Any = Id(1)
var changing: Any = Id(2)
private val hidden: Any = Id(3)
var nullable: Any? = null
val named: Named = Label("n")
var unsigned: Any = 1u

object Single {
    var held: Any = 0
}

class Plain {
    var held: Any = 0
}

class Holder {
    companion object {
        val held: Any = Id(4)
        var rewritten: Any = Id(5)
    }
}

fun box(): String {
    if (top.toString() != "Id(x=1)") return "top: $top"
    if (changing.toString() != "Id(x=2)") return "var: $changing"
    if (hidden.toString() != "Id(x=3)") return "private: $hidden"
    changing = Id(6)
    if (changing.toString() != "Id(x=6)") return "write: $changing"
    nullable = Id(7)
    if (nullable.toString() != "Id(x=7)") return "nullable: $nullable"
    if (named !is Label || named.name() != "n") return "interface: $named"
    if (unsigned !is UInt) return "unsigned: $unsigned"
    unsigned = 2u
    if (unsigned !is UInt) return "unsigned write: $unsigned"
    if (Holder.held.toString() != "Id(x=4)") return "companion: ${Holder.held}"
    Holder.rewritten = Id(8)
    if (Holder.rewritten.toString() != "Id(x=8)") return "companion write: ${Holder.rewritten}"
    Single.held = Id(9)
    if (Single.held.toString() != "Id(x=9)") return "object write: ${Single.held}"
    val plain = Plain()
    plain.held = Id(10)
    if (plain.held.toString() != "Id(x=10)") return "class write: ${plain.held}"
    return "OK"
}
