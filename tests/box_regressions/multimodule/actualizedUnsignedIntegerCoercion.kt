// LANGUAGE: +MultiPlatformProjects +ImplicitSignedToUnsignedIntegerConversion
// ALLOW_KOTLIN_PACKAGE
// WITH_STDLIB

// MODULE: common
// FILE: Coercion.kt
package kotlin.internal
@Retention(AnnotationRetention.SOURCE)
annotation class ImplicitIntegerCoercion

// FILE: Common.kt
import kotlin.internal.ImplicitIntegerCoercion

expect class SignedCarrier
expect value class Count internal constructor(internal val data: SignedCarrier)

class Selection {
    val result: String
    constructor(@ImplicitIntegerCoercion count: Count) { result = "numeric" }
    constructor(text: String) { result = text }
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual typealias SignedCarrier = Int
actual typealias Count = UInt

fun box(): String {
    if (Selection(42).result != "numeric") return "coercion"
    if (Selection(42u).result != "numeric") return "unsigned"
    return Selection("OK").result
}
