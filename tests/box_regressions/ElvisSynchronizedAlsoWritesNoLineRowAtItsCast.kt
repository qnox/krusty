// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `synchronized` and `Runtime.addShutdownHook` are JVM APIs, and the line rows
// this pins exist only in JVM class files.
// WITH_STDLIB
// The erased result of an inlined `also` that an elvis passes on is narrowed without a line row
// of its own: the lambda's closing line is already the one in effect.
class Testbed(val n: Int) {
    fun close() {}

    companion object {
        fun start(option: String?): Testbed = Testbed(1)
    }
}

class Registry {
    private var testbed: Testbed? = null
    private val lock = Any()

    fun acquire(option: String?): Testbed =
        testbed ?: synchronized(lock) {
            testbed ?: Testbed.start(option).also {
                testbed = it
                Runtime.getRuntime().addShutdownHook(Thread { runCatching { it.close() } })
            }
        }
}

class Session {
    fun <T> get(key: String): T? = null

    fun put(key: String, value: Any) {}
}

fun resolve(id: String, session: Session?): String {
    val key = "k:$id"
    return session?.get<String>(key)
        ?: discover(id).also { session?.put(key, it) }
}

fun discover(id: String): String = id

fun box(): String =
    if (Registry().acquire(null).n == 1 && resolve("a", null) == "a") "OK" else "no"
