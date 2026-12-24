// MODULE: lib
// FILE: Lib.kt
data class LibUnitBox(val x: Unit)
data class LibGenericUnit<T : Unit>(val x: T)

// MODULE: main(lib)
// FILE: CrossModuleUnitDataClassComponent.kt
fun box(): String {
    val b = LibUnitBox(Unit)
    val (u) = b
    b.component1()
    val asAny: Any = b.component1()
    val g = LibGenericUnit(Unit)
    val (gu) = g
    return if (u == Unit && asAny == Unit && gu == Unit && b.copy() == b) "OK" else "fail"
}
