// PLATFORM-SPECIFIC: `Reading < 0.0` is a call of the actual `Float.compareTo(Double)` member. kotlinc's
// Native backend orders -0.0 before 0.0 there while its JVM backend compares IEEE values, so only the
// byte-for-byte JVM comparison and the Native run use this program.
// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
expect class Count {
    operator fun compareTo(other: Int): Int

    fun toDouble(): Double
}

expect class Reading {
    operator fun compareTo(other: Double): Int
}

fun commonReading(value: Reading): Boolean = value < 0.0

fun commonValue(value: Count): String {
    if (value <= 0) return "compare"
    if (value.toDouble() != 7.0) return "convert"
    return "OK"
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual typealias Count = Long
actual typealias Reading = Float

fun box(): String {
    if (!commonReading(-0.0f)) return "negative zero"
    if (commonReading(0.0f)) return "positive zero"
    if (commonReading(Float.NaN)) return "unordered NaN"
    return commonValue(7L)
}
