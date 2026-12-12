// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: Common.kt

expect enum class Mode {
    Fast, Slow
}

expect annotation class SelectedModes(vararg val value: Mode)

@SelectedModes(Mode.Fast, Mode.Slow)
fun commonMode(mode: Mode): String = when (mode) {
    Mode.Fast -> "O"
    Mode.Slow -> "K"
    else -> error("Unknown mode")
}

// MODULE: platform()()(common)
// FILE: Platform.kt

enum class PlatformMode {
    Fast, Slow
}

annotation class PlatformSelectedModes(vararg val value: PlatformMode)

actual typealias Mode = PlatformMode
actual typealias SelectedModes = PlatformSelectedModes

fun box(): String = commonMode(Mode.Fast) + commonMode(Mode.Slow)
