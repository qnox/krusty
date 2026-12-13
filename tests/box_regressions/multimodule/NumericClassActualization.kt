// KOTLINC_VERSION: [2.5.0,)
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: kotlinc-native and kotlinc-wasm 2.5.0 fail on implicit Int -> Long widening
// of `@NumericClass(Int::class)` in common code; NumericClassPortableActualization.kt keeps
// all target-agnostic @NumericClass actualization forms ungated across JVM, Wasm, and Native.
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

fun checkConversion(): String {
    val first: Long = expectedAmount()
    val second: Long = expectedDelta()
    val widened: Long = expectedCount()
    val viaExtension: Long = expectedCount().addBase()
    if (first + second != 42L) return "unexpected amount: $first + $second"
    if (widened != 20L) return "unexpected count: $widened"
    if (viaExtension != 30L) return "unexpected extension: $viaExtension"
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
