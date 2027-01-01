// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Entry(val values: Map<String, Any?>)

class Registry {
    val entries = mutableMapOf<String, Entry>()

    suspend fun touch(id: String): Entry {
        val entry = entries[id]!!
        val updated = Entry(entry.values.toMutableMap().apply { put("state", "touched") })
        entries[id] = updated
        return updated
    }

    suspend fun touchInPlace(id: String): Entry =
        Entry(entries[id]!!.values.toMutableMap().also { it["state"] = "again" })

    suspend fun touchWithLet(id: String): Entry {
        entries[id]?.let { entry ->
            val updated = Entry(entry.values.toMutableMap().apply { put("state", "let") })
            entries[id] = updated
        }
        return entries[id]!!
    }
}

fun box(): String {
    val registry = Registry()
    registry.entries["a"] = Entry(mapOf("state" to "new"))
    var result = ""
    val block: suspend () -> Unit = {
        result += registry.touch("a").values["state"]
        result += registry.touchInPlace("a").values["state"]
        registry.touchWithLet("a")
        result += registry.entries["a"]!!.values["state"]
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (result == "touchedagainlet") "OK" else result
}
