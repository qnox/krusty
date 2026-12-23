// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// Top-level and named-object properties remain semantic property operations across the file
// boundary. The JVM alone chooses their static field containers (the file facade and object class).
// FILE: JvmFieldDeclarations.kt

package lib
@JvmField var top: Int = 1
object Values {
    @JvmField var member: Int = 2
}
// FILE: JvmFieldUses.kt

package lib
fun box(): String {
    top = 3
    Values.member = 4
    return if (top == 3 && Values.member == 4) "OK" else "fail"
}
