// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `String.format` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String {
val s = String.format("%s-%s-%s", "a", "b", "c")
return if (s == "a-b-c") "OK" else "FAIL:$s"
}
