// WITH_STDLIB
import kotlin.coroutines.*

fun shellQuote(s: String): String = "'$s'"
suspend fun exec(cmd: String): String = cmd

class Api(private val host: String) {
    private fun cmd(): String = if (host.isNotBlank()) "docker -H $host" else "docker"

    suspend fun create(name: String, config: Map<String, Any?>): String {
        val image = config["Image"] as? String ?: error("Missing Image")
        val env = (config["Env"] as? List<*>)?.filterIsInstance<String>() ?: emptyList()
        val labels = (config["Labels"] as? Map<*, *>)?.entries ?: emptySet()
        val line =
            buildString {
                append("${cmd()} create --name $name")
                for (e in env) append(" -e ${shellQuote(e)}")
                for ((k, v) in labels) append(" -l ${shellQuote("$k=$v")}")
                val hostConfig = config["HostConfig"] as? Map<*, *>
                if (hostConfig != null) {
                    val cpus = hostConfig["CPUs"] as? String
                    if (cpus != null) append(" --cpus=$cpus")
                    val memory = hostConfig["Memory"] as? String
                    if (memory != null) append(" --memory=$memory")
                    val binds = hostConfig["Binds"] as? List<*>
                    binds?.forEach { append(" -v $it") }
                }
                append(" $image")
            }
        val result = exec(line)
        return result.trim()
    }
}

fun box(): String {
    var result = ""
    val body: suspend () -> Unit = {
        result = Api("h").create("n", mapOf("Image" to "i", "Env" to listOf("A=1")))
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "docker -H h create --name n -e 'A=1' i") "OK" else result
}
