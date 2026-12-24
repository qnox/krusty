// WITH_STDLIB
// A suspend function returns its value in the `Object` result slot, so a bridged call's result
// (`HashMap.get`) reaches it with no cast to the declared type.
import kotlin.coroutines.*

class Instance(val name: String)

interface Provider {
    suspend fun find(key: String): Instance?
}

class MapProvider : Provider {
    private val instances = HashMap<String, Instance>()

    fun register(instance: Instance) {
        instances[instance.name] = instance
    }

    override suspend fun find(key: String): Instance? = instances[key]

    suspend fun findGet(key: String): Instance? = instances.get(key)
}

fun <T> run(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val provider = MapProvider()
    provider.register(Instance("a"))
    if (run { provider.find("a") }?.name != "a") return "find"
    if (run { provider.findGet("a") }?.name != "a") return "findGet"
    if (run { provider.find("b") } != null) return "missing"
    return "OK"
}
