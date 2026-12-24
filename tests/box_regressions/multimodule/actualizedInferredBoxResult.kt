// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: common.kt
expect class S
expect fun value(): S

fun test(): S = value()

// MODULE: platform()()(common)
// FILE: platform.kt
actual typealias S = String
actual fun value(): S = "OK"

fun box() = test()
