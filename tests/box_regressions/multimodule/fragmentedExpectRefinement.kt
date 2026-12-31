// LANGUAGE: +MultiPlatformProjects +ExpectRefinement
// WITH_STDLIB
// An `expect` class of the common fragment is refined with one more member in an intermediate
// fragment; each fragment's code calls the members it can see, and the platform supplies both.
// MODULE: common
// FILE: Common.kt
package badges

expect class Badge {
    fun initial(): String
}

fun fromCommon(badge: Badge): String = badge.initial()

// MODULE: intermediate()()(common)
// FILE: Intermediate.kt
package badges

@OptIn(kotlin.ExperimentalMultiplatform::class)
@kotlin.experimental.ExpectRefinement
expect class Badge {
    fun initial(): String
    fun rest(): String
}

fun fromIntermediate(badge: Badge): String = badge.initial() + badge.rest()

// MODULE: platform()()(intermediate)
// FILE: Platform.kt
package badges

actual class Badge {
    actual fun initial(): String = "O"
    actual fun rest(): String = "K"
}

fun box(): String {
    val badge = Badge()
    if (fromCommon(badge) != "O") return "Fail common: ${fromCommon(badge)}"
    return fromIntermediate(badge)
}
