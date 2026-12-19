open class Base {
protected open fun f(): Int = 1
}
fun box(): String {
class Local : Base() {
override fun f(): Int = 2
fun g(): Int = f()
}
return if (Local().g() == 2) "OK" else "fail"
}
