// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// The subclass's reads of the hoisted protected statics link and run.
// FILE: Owner.kt
open class Owner {
    companion object {
        @JvmField protected val base: Int = 1
        @JvmField protected var label: String = "a"
    }
}
// FILE: User.kt
class User : Owner() {
    fun describe(): String = label + base
}

fun box(): String = if (User().describe() == "a1") "OK" else "fail"
