// A call leaving out a default of an abstract interface member a dependency module declares,
// whether the receiver implements it by delegation (`by`) or by an object of the dependency.
// MODULE: lib
interface A {
    fun foo(x: Int, y: String = "OK"): String
}
object AImpl : A {
    override fun foo(x: Int, y: String): String = y
}
// MODULE: app(lib)
class C : A by AImpl {}
fun box(): String {
    return C().foo(1)
}
