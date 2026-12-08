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

expect fun expectedAmount(): Amount
expect fun expectedDelta(): Amount

fun checkConversion(): String {
    val first: Long = expectedAmount()
    val second: Long = expectedDelta()
    return if (first + second == 42L) "OK" else "unexpected amount: $first + $second"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package numericclass

actual typealias Amount = Long
actual fun expectedAmount(): Amount = 41L
actual fun expectedDelta(): Amount = 1L
fun box(): String = checkConversion()
