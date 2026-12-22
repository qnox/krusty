// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

enum class ExternalEnum : java.util.function.Supplier<String> {
    ONLY;
    override fun get(): String = "OK"
}

fun box(): String = ExternalEnum.ONLY.get()
