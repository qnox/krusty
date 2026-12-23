// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// FILE: Lib.kt

open class Result {
    companion object {
        @JvmField
        val NAME: String = "r"
    }
}
// FILE: Use.kt

fun name(): String = Result.NAME

fun box(): String = if (name() == "r") "OK" else "F"
