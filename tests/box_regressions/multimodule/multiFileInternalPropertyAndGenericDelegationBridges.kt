// FILE: base.kt
interface IGen<T> {
    fun getIt(): T
}

open class IntPropBase<T>(init: T) {
    internal open var mixed: T = init
}

open class VisBase : IntPropBase<String>("M") {
    public override var mixed: String = "M"
}

open class VisSubBase : VisBase()

class GenImpl : IGen<String> {
    override fun getIt(): String = "G"
}

open class GenDelBase(d: IGen<String>) : IGen<String> by d

// FILE: sub.kt
interface IVal2 {
    val mixed: Any
}

interface IGen2<T> : IGen<T>

class VisSub : VisSubBase()

class VisSubWithVal : VisSubBase(), IVal2

class GenDelSub(d: IGen<String>) : GenDelBase(d), IGen2<String>

fun box(): String {
    val v: IntPropBase<String> = VisSub()
    v.mixed = "N"
    val v2: IVal2 = VisSubWithVal()
    val g: IGen2<String> = GenDelSub(GenImpl())
    return if (v.mixed == "N" && v2.mixed == "M" && g.getIt() == "G") "OK" else "FAIL"
}
