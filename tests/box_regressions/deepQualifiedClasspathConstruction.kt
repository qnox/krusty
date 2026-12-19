// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String {
  val a = java.util.ArrayList<String>()
  a.add("OK")
  return a[0]
}
