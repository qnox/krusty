// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String =
  if (java.util.ArrayList::class.simpleName == "ArrayList") "OK" else "no"
