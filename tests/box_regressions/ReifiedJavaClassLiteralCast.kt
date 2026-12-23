// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `T::class.java` is `java.lang.Class`, which only the JVM has.
interface Facet

class Registry {
    val registered = mutableListOf<Class<*>>()
    fun register(id: String, type: Class<*>, provider: () -> Facet) {
        registered.add(type)
    }
}

inline fun <reified T : Facet> Registry.registerFacet(id: String, noinline provider: () -> T) =
    register(id, T::class.java, provider)

inline fun <reified T : Any> classOf(): Class<T> = T::class.java

class Audit : Facet

fun box(): String {
    val registry = Registry()
    registry.registerFacet<Audit>("audit") { Audit() }
    if (registry.registered != listOf<Class<*>>(Audit::class.java)) return "FAIL registered"
    if (classOf<String>() != String::class.java) return "FAIL classOf"
    return boxAnonymous()
}

interface Named { val type: Class<*> }

inline fun <reified T : Any> namedOf(): Named = object : Named {
    override val type: Class<*> = T::class.java
}

fun boxAnonymous(): String {
    if (namedOf<String>().type != String::class.java) return "FAIL anonymous"
    return "OK"
}
