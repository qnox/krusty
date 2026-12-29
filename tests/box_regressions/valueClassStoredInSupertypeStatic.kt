// A static declared as a supertype of the value class it holds keeps the box: a top-level `val`,
// `var` and private `val`, their later writes, and a companion's properties.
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
    return "OK"
}
