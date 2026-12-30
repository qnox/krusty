interface Base<T> { fun foo(a: T): T }
class Impl<D : Base<D>>(val a: D) : Base<D> by a
open class Wrapper<K, V>(private val m: Map<K, V>) : Map<K, V> by m
class Keyed(m: Map<String, Int>) : Wrapper<String, Int>(m)
typealias Alias<X> = Base<X>
abstract class Aliased<T>(b: Alias<T>) : Alias<T> by b
class Concrete : Aliased<String>(object : Base<String> { override fun foo(a: String) = a })

interface I { fun f(): String }
interface J { fun f(): String }
object Delegate : I { override fun f() = "OK" }
open class A(i: I) : I by i
class B(i: I) : A(i), J

fun box(): String {
    if (B(Delegate).f() != "OK") return "fail inherited delegation"
    return Concrete().foo("OK")
}
