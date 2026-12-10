// A call leaving out a default of an abstract interface member a dependency module declares,
// through the interface type, on an object the dependency also declares.
// MODULE: lib
interface A {
    fun foo(x: Int, y: String = "OK"): String
}
object AImpl : A {
    override fun foo(x: Int, y: String): String = y
}
// MODULE: app(lib)
fun box(): String {
    val a: A = AImpl
    return a.foo(1)
}
