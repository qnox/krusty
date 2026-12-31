interface I { fun f(): String }
interface J { fun f(): String }
object Delegate : I { override fun f() = "OK" }
open class A(i: I) : I by i
class B(i: I) : A(i), J
fun box() = B(Delegate).f()
