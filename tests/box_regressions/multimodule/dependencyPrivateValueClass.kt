// MODULE: lib
// FILE: Lib.kt
package privatevalueclass

private OPTIONAL_JVM_INLINE_ANNOTATION value class Meter(val raw: Int) {
    val doubled: Int get() = raw * 2
    fun add(other: Meter): Meter = Meter(raw + other.raw)
}

internal OPTIONAL_JVM_INLINE_ANNOTATION value class SharedBits(val bits: Int)

private OPTIONAL_JVM_INLINE_ANNOTATION value class SharedView(val inner: SharedBits) {
    fun total(offset: Int): Int = inner.bits + offset
}

private fun inspect(m: Meter, v: SharedView): Int = m.doubled + m.raw + v.total(5)

fun checkPrivateValueClasses(): String {
    val a = Meter(4).add(Meter(3))
    val b = SharedView(SharedBits(10))
    val sum = inspect(a, b)
    if (sum != 36) return "fail:$sum"
    val nullable: Meter? = if (sum > 0) a else null
    if (nullable == null || nullable.raw != 7) return "fail-nullable"
    return "OK"
}

// MODULE: main(lib)
// FILE: Main.kt
import privatevalueclass.checkPrivateValueClasses

fun box(): String = checkPrivateValueClasses()
