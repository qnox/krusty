// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +MultiPlatformProjects
// ALLOW_KOTLIN_PACKAGE
// MODULE: common
// FILE: Annotation.kt
package kotlin

import kotlin.reflect.KClass

@Target(AnnotationTarget.CLASS)
@Retention(AnnotationRetention.SOURCE)
annotation class NumericClass(vararg val actualizations: KClass<*>)

// FILE: Common.kt
package numericclass

@NumericClass(Long::class)
expect class Amount {
    fun toLong(): Long
}

@NumericClass(Int::class)
expect class Count {
    fun toInt(): Int
    fun toLong(): Long
}

expect fun expectedAmount(): Amount
expect fun expectedDelta(): Amount
expect fun expectedCount(): Count

fun Long.addBase(): Long = this + 10L
fun Int.addIntBase(): Int = this + 5

fun checkConversion(): String {
    val first: Long = expectedAmount()
    val second: Long = expectedDelta()
    val count: Int = expectedCount()
    val viaLongExt: Long = expectedAmount().addBase()
    val viaIntExt: Int = expectedCount().addIntBase()
    val explicitLong: Long = expectedCount().toLong()
    if (first + second != 42L) return "unexpected amount: $first + $second"
    if (count != 20) return "unexpected count: $count"
    if (viaLongExt != 51L) return "unexpected long extension: $viaLongExt"
    if (viaIntExt != 25) return "unexpected int extension: $viaIntExt"
    if (explicitLong != 20L) return "unexpected explicit toLong: $explicitLong"
    return "OK"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package numericclass

actual typealias Amount = Long
actual typealias Count = Int
actual fun expectedAmount(): Amount = 41L
actual fun expectedDelta(): Amount = 1L
actual fun expectedCount(): Count = 20
fun box(): String = checkConversion()
