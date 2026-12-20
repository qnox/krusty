// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: JVM call-site descriptor bytecode parity across diamond fake-override hierarchies.
interface ParamBase<T> {
    fun test(p: T): String
    val T.prop: String
}

interface ParamSpecific : ParamBase<String> {
    override fun test(p: String): String
    override val String.prop: String
}

interface ParamDiamond : ParamBase<String>, ParamSpecific

class ParamImpl : ParamDiamond {
    override fun test(p: String): String = p
    override val String.prop: String get() = this
}

interface SuperFirstIface<T> {
    fun echo(x: T): String
}

open class SuperFirstClass : SuperFirstIface<String> {
    override fun echo(x: String): String = x
}

class SuperFirstSub : SuperFirstIface<String>, SuperFirstClass()

interface DeepRoot {
    fun deep(): Any
}

interface DeepRight : DeepRoot {
    override fun deep(): CharSequence = "OK"
}

interface DeepMid1 : DeepRoot
interface DeepMid2 : DeepMid1
interface DeepDiamond : DeepMid2, DeepRight
class DeepImpl : DeepDiamond

interface NarrowR1 {
    fun narrow(): Any
}

interface NarrowR2 : NarrowR1 {
    override fun narrow(): String = "R2"
}

interface NarrowDiamond : NarrowR1, NarrowR2
class NarrowImpl : NarrowDiamond

interface PropBox<T> {
    val x: T
}

interface PropInt : PropBox<Int> {
    override val x: Int
}

interface PropDiamond : PropBox<Int>, PropInt
class ImplProp : PropDiamond {
    override val x: Int get() = 40
}

interface FuncBox<T> {
    fun getBoxed(): T
}

interface FuncInt : FuncBox<Int> {
    override fun getBoxed(): Int
}

interface Both : FuncBox<Int>, FuncInt
class ImplBoth : Both {
    override fun getBoxed(): Int = 2
}

interface VarBase<T> {
    var y: T
}

interface VarSpecific : VarBase<String> {
    override var y: String
}

interface VarDiamond : VarBase<String>, VarSpecific
class ImplVar : VarDiamond {
    override var y: String
        get() = "var"
        set(value) {}
}

interface ValBase<T> {
    val xv: T
}

interface VarOverVal : ValBase<String> {
    override var xv: String
}

interface ValVarDiamond : ValBase<String>, VarOverVal
class ImplValVar : ValVarDiamond {
    override var xv: String
        get() = "xv"
        set(value) {}
}

interface UnitBase<T> {
    fun u(): T
}

interface UnitSpecific : UnitBase<Unit> {
    override fun u() {}
}

interface UnitDiamond : UnitBase<Unit>, UnitSpecific
class UnitImpl : UnitDiamond

fun box(): String {
    val paramD: ParamDiamond = ParamImpl()
    val paramRes = paramD.test("O") + with(paramD) { "K".prop }
    if (paramRes != "OK") return "fail param: $paramRes"

    val sf = SuperFirstSub()
    if (sf.echo("SF") != "SF") return "fail superFirst"

    val deepImpl = DeepImpl()
    if (deepImpl.deep() != "OK") return "fail deep"

    val narrowImpl = NarrowImpl()
    val narrowed: String = narrowImpl.narrow()
    if (narrowed != "R2" || narrowImpl.narrow() != "R2") return "fail narrow"

    val p: PropDiamond = ImplProp()
    val b: Both = ImplBoth()
    if (p.x + b.getBoxed() != 42) return "fail boxed"

    val v: VarDiamond = ImplVar()
    v.y = "next"
    if (v.y != "var") return "fail var"

    val vv: ValVarDiamond = ImplValVar()
    val vvWrite: VarOverVal = vv
    vvWrite.xv = "next"
    if (vv.xv != "xv") return "fail valVar"

    val u = UnitImpl()
    u.u()

    return "OK"
}
