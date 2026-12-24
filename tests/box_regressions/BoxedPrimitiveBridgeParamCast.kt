interface IIntParam { fun bar(x: Int): String }
open class BaseNumParam<T : Number> {
    open fun bar(x: T): String = "num:$x"
}
class ChildParamNum : BaseNumParam<Int>(), IIntParam

open class BaseCompParam<T : Comparable<T>> {
    open fun baz(x: T): String = "comp:$x"
}
interface IIntCompParam { fun baz(x: Int): String }
class ChildParamComp : BaseCompParam<Int>(), IIntCompParam

open class BaseAnyParam<T> {
    open fun qux(x: T): String = "any:$x"
}
interface IIntAnyParam { fun qux(x: Int): String }
class ChildParamAny : BaseAnyParam<Int>(), IIntAnyParam

fun box(): String {
    val p1: IIntParam = ChildParamNum()
    val p2: IIntCompParam = ChildParamComp()
    val p3: IIntAnyParam = ChildParamAny()
    return if (
        p1.bar(1) == "num:1" &&
        p2.baz(2) == "comp:2" &&
        p3.qux(3) == "any:3"
    ) "OK" else "FAIL"
}
