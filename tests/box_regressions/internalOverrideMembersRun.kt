open class Base {
internal open fun f(): Int = 1
}
class Derived : Base() {
override fun f(): Int = 2
}
fun box(): String = if (Derived().f() == 2) "OK" else "fail"
