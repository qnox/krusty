// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: exercises overloaded Java static methods (java.lang.Math.abs, java.lang.String.valueOf); common package/companion overloads are covered in qualifiedOverloadedCallWithNotNullWrappedArg.kt.

import java.lang.Math
import java.lang.String as JString

fun nullableInt(): Int? = -7
fun nullableLong(): Long? = -11L
fun nullableBool(): Boolean? = true

class Box {
    fun getStr(): String? = "hello"
    fun getInt(): Int? = -5
}

val topAbsInt = Math.abs(nullableInt()!!)
val topAbsLong = Math.abs(nullableLong()!!)
val topValueBool = JString.valueOf(nullableBool()!!)

class Holder {
    private fun readViaStatic(s: Box) = JString.valueOf(s.getStr()!!)
    private fun readMath(s: Box) = Math.abs(s.getInt()!!)
    private fun classSuper() = JString.valueOf(Holder::class.java.getSuperclass()!!)

    fun check(): String {
        val box = Box()
        val s = readViaStatic(box)
        if (s != "hello") return "readViaStatic: $s"
        val m = readMath(box)
        if (m != 5) return "readMath: $m"
        val sup = classSuper()
        if (sup != "class java.lang.Object") return "classSuper: $sup"
        return "OK"
    }
}

fun box(): String {
    if (topAbsInt != 7) return "topAbsInt: $topAbsInt"
    if (topAbsLong != 11L) return "topAbsLong: $topAbsLong"
    if (topValueBool != "true") return "topValueBool: $topValueBool"
    return Holder().check()
}
