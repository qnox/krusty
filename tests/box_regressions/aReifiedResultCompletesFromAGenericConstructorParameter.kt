inline fun <reified T : Any> Any?.cast(): T = this as T

class P<T>(val x: T)
class A<T>(val p: P<T>, val v: T)

fun f(p: Any, v: Any): A<*> = A(p.cast(), v)

fun box(): String = if (f(P<Any>("O"), "K").v == "K") "OK" else "Fail"
