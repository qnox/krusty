// An interface's overloads and property implemented by members a class inherits from a superclass
// that does not implement the interface: every overload is matched against one member family.
class A(val x: Int)
class B(val x: Int)
class C(val x: Int)

interface Visitor {
    val label: String
    fun visit(node: A): String
    fun visit(node: B): String
    fun visit(node: C): String
    fun visit(node: String): String
}

open class Renderer {
    val label: String get() = "r"
    fun visit(node: A): String = "A" + node.x
    fun visit(node: B): String = "B" + node.x
    open fun visit(node: C): String = "C" + node.x
}

class Plain : Renderer(), Visitor {
    override fun visit(node: C): String = "c" + node.x
    override fun visit(node: String): String = node
}

fun render(visitor: Visitor): String =
    visitor.label + visitor.visit(A(1)) + visitor.visit(B(2)) + visitor.visit(C(3)) + visitor.visit("s")

fun box(): String {
    val rendered = render(Plain())
    return if (rendered == "rA1B2c3s") "OK" else rendered
}
