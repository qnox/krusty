// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `::class.java` reaches a JDK or JVM-only API; other targets have no equivalent.
// The annotation interface and its companion load and verify on the JVM: reading the companion
// goes through the annotation's `Companion` field, and the class literal is an annotation type.

annotation class Tagged {
    companion object {
        const val LIMIT = 1
        fun named() = "tagged"
    }
}

fun box(): String {
    val companion = Tagged
    if (!Tagged::class.java.isAnnotation) return "fail: not an annotation"
    if (companion.named() != "tagged") return "fail: companion"
    return if (Tagged.LIMIT == 1) "OK" else "fail: limit"
}
