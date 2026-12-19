// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.lang` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String = if (java.lang.Integer.parseInt("1") == 1) "OK" else "no"
