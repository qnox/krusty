interface IAny {
    operator fun component1(): Any
}

interface IUnit {
    operator fun component1(): Unit
}

data class OverAny(val x: Unit) : IAny
data class OverStr(val x: String) : IAny
data class OverUnit(val x: Unit) : IUnit

fun box(): String {
    val oa: IAny = OverAny(Unit)
    val os: IAny = OverStr("ok")
    val ou: IUnit = OverUnit(Unit)
    val (u1) = oa
    val (u2) = ou
    val (s1) = os
    val (u3) = OverAny(Unit)
    val (u4) = OverUnit(Unit)
    return if (u1 == Unit && u2 == Unit && s1 == "ok" && u3 == Unit && u4 == Unit) "OK" else "fail"
}
