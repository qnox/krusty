abstract class Counter {
protected abstract fun <T> countTime(block: () -> T): T
protected abstract fun plain(): Int
protected open fun openMeth(): Int = 1
}
abstract class Middle : Counter() {
abstract override fun plain(): Int
}
class Simple : Middle() {
override fun <T> countTime(block: () -> T): T = block()
override fun plain(): Int = 2
override fun openMeth(): Int = 3
fun callAll(): Int = countTime { 1 } + plain() + openMeth()
}
open class Widened {
protected open fun keep(): Int = 1
}
class Explicit : Widened() {
public override fun keep(): Int = 4
}
interface Iface { fun m(): Int }
class Impl : Iface { override fun m(): Int = 6 }
open class BothBase { protected open fun f(): Int = 1 }
interface BothIface { fun f(): Int }
class Both : BothBase(), BothIface { override fun f(): Int = 7 }
open class PropBase {
protected open val p: Int = 1
protected open var q: Int = 2
}
class PropDerived : PropBase() {
override val p: Int = 3
override var q: Int = 4
fun sum(): Int = p + q
}
enum class Mode {
SLOW { override fun rate(): Int = 12 };
protected abstract fun rate(): Int
fun base(): Int = rate()
}
open class ParamBase { protected open val x: Int = 1 }
class ParamDerived(override val x: Int) : ParamBase() {
fun read(): Int = x
}
fun box(): String {
val total = Simple().callAll() + Explicit().keep() + Impl().m() +
Both().f() + PropDerived().sum() + Mode.SLOW.base() + ParamDerived(8).read()
return if (total == 50) "OK" else "fail: " + total
}
