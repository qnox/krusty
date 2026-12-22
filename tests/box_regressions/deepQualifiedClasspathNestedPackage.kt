// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String {
  val a = java.util.concurrent.atomic.AtomicInteger(1)
  return if (a.get() == 1) "OK" else "no"
}
