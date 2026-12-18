// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java` reaches a JDK or JVM-only API; other targets have no equivalent.

class JavaValue { val io: String = "OK" }
class Host { val java = JavaValue(); fun result(): String = java.io }
fun box(): String = Host().result()
