// LANGUAGE: +MultiPlatformProjects +ImplicitSignedToUnsignedIntegerConversion
// ALLOW_KOTLIN_PACKAGE
// WITH_STDLIB

// MODULE: common
// FILE: Coercion.kt
package kotlin.internal

@Retention(AnnotationRetention.SOURCE)
annotation class ImplicitIntegerCoercion

// FILE: Carriers.kt
package constructors

expect class SignedCarrier
expect value class Count internal constructor(internal val data: SignedCarrier)

// FILE: Selection.kt
package constructors

import kotlin.internal.ImplicitIntegerCoercion

class Selection {
    val result: String

    constructor(@ImplicitIntegerCoercion first: Count, @ImplicitIntegerCoercion second: Count) {
        result = "unsigned"
    }

    constructor(message: String) {
        result = message
    }
}

// MODULE: platform()()(common)
// FILE: ActualCarriers.kt
package constructors

actual typealias SignedCarrier = Int
actual typealias Count = UInt

// FILE: Calls.kt
package constructors

fun box(): String {
    if (Selection(20, 22u).result != "unsigned") return "signed coercion"
    if (Selection(20u, 22u).result != "unsigned") return "unsigned constructor"
    return Selection("OK").result
}
