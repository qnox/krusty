// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// A subclass in another file reads and writes the inherited fields, so it links and runs.
// FILE: Parent.kt
sealed class Parent {
    @JvmField protected var depth: Int = 0
    @JvmField protected val slots: IntArray = IntArray(4)
}
// FILE: Child.kt
class Child : Parent() {
    fun push(value: Int): Int {
        slots[depth] = value
        depth++
        return slots[depth - 1]
    }
}

fun box(): String = if (Child().push(7) == 7) "OK" else "fail"
