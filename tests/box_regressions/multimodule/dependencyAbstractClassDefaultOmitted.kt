// A call omitting a default argument of an interface or abstract class member another module declares reaches the
// declaring module's default entry, though the member has no body to export.

// MODULE: lib
interface A {
    fun foo(x: Int, y: String = "OK"): String
}

abstract class Base {
    abstract fun bar(x: Int, y: String = "O"): String
}

object AImpl : A {
    override fun foo(x: Int, y: String): String = y
}

class BaseImpl : Base() {
    override fun bar(x: Int, y: String): String = y + "K"
}

// MODULE: main(lib)
fun box(): String {
    val a: A = AImpl
    if (a.foo(1) != "OK") return "FAIL interface: ${a.foo(1)}"
    val base: Base = BaseImpl()
    if (base.bar(1) != "OK") return "FAIL abstract class: ${base.bar(1)}"
    return "OK"
}
