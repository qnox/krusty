// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
expect class Count {
    operator fun compareTo(other: Int): Int

    fun toDouble(): Double
}

fun commonValue(value: Count): String {
    if (value <= 0) return "compare"
    if (value.toDouble() != 7.0) return "convert"
    return "OK"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual typealias Count = Long

fun box(): String = commonValue(7L)
