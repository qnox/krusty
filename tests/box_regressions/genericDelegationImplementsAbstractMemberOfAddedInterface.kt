interface G<T> { fun g(t: T): T }
interface K { fun g(t: String): String }
object GS : G<String> { override fun g(t: String) = t }
open class B<T>(g: G<T>) : G<T> by g
class C(g: G<String>) : B<String>(g), K
open class B2<U>(g: G<U>) : B<U>(g)
class C2(g: G<String>) : B2<String>(g), K

interface GL<T> { fun h(t: List<T>): T }
interface KL { fun h(t: List<String>): String }
object GLS : GL<String> { override fun h(t: List<String>) = t.single() }
open class BL<T>(g: GL<T>) : GL<T> by g
class CL(g: GL<String>) : BL<String>(g), KL

interface GF { fun <X> m(x: X): X }
interface KF { fun <Y> m(x: Y): Y }
object GFI : GF { override fun <X> m(x: X) = x }
open class BF(g: GF) : GF by g
class CF(g: GF) : BF(g), KF

fun box(): String {
    val k: K = C(GS)
    val k2: K = C2(GS)
    val kl: KL = CL(GLS)
    val kf: KF = CF(GFI)
    return k.g("O") + k2.g("K") + kl.h(listOf("")) + kf.m("")
}
