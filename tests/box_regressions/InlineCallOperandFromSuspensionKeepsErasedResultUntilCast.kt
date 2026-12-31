import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface Costs {
    suspend fun byName(): Map<String, List<String>>
}

class Fixed(private val values: Map<String, List<String>>) : Costs {
    override suspend fun byName(): Map<String, List<String>> = values
}

suspend fun sizeChecked(costs: Costs): Int {
    val found = checkNotNull(costs.byName()["T"])
    return found.size
}

suspend fun sizeRequired(costs: Costs): Int {
    val found = requireNotNull(costs.byName().get("T")) { "missing" }
    return found.size
}

suspend fun sizeLocalMap(costs: Costs): Int {
    val all = costs.byName()
    val found = checkNotNull(all["T"])
    return found.size
}

suspend fun missing(costs: Costs): String =
    try {
        checkNotNull(costs.byName()["U"]).size.toString()
    } catch (e: IllegalStateException) {
        "none"
    }

fun box(): String {
    val costs = Fixed(mapOf("T" to listOf("a", "b", "c")))
    var result = ""
    suspend {
        result = "${sizeChecked(costs)}${sizeRequired(costs)}${sizeLocalMap(costs)}${missing(costs)}"
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (result != "333none") return "fail: $result"
    return "OK"
}
