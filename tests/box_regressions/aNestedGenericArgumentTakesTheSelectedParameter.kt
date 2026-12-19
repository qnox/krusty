
class Cfg(val port: Int)

class Registry {
    fun instance(endpoints: Map<String, List<Cfg>>): Int = endpoints.size
    fun register(): Int = instance(mapOf("m" to emptyList()))
}

fun overloaded(endpoints: Map<String, List<Cfg>>): Int = endpoints.size
fun overloaded(endpoints: Map<String, List<Cfg>>, extra: Int): Int = endpoints.size + extra

fun box(): String {
    if (Registry().register() != 1) return "member"
    if (overloaded(mapOf("a" to emptyList(), "b" to listOf(Cfg(1)))) != 2) return "overloaded"
    return "OK"
}
