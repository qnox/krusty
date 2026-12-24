// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the bug is in the JVM-only line count that feeds the source map and the
// continuation's debug metadata (`l`/`nl`). Native and Wasm have neither, and their KLIB lanes
// decline this program for a different, unrelated reason ("a suspend function that suspends"),
// so it cannot show the regression there.
// A default value an interface declares in a long file leaves the line count of the implementing
// file alone, so the inlined suspension point there resumes on that file's own line.
// FILE: api.kt
interface Api {
    suspend fun list(type: String = "snapshot"): List<String>
}

fun filler0(): Int = 0
fun filler1(): Int = 1
fun filler2(): Int = 2
fun filler3(): Int = 3
fun filler4(): Int = 4
fun filler5(): Int = 5
fun filler6(): Int = 6
fun filler7(): Int = 7
fun filler8(): Int = 8
fun filler9(): Int = 9
fun filler10(): Int = 10
fun filler11(): Int = 11
fun filler12(): Int = 12
fun filler13(): Int = 13
fun filler14(): Int = 14
fun filler15(): Int = 15
fun filler16(): Int = 16
fun filler17(): Int = 17
fun filler18(): Int = 18
fun filler19(): Int = 19
fun filler20(): Int = 20
fun filler21(): Int = 21
fun filler22(): Int = 22
fun filler23(): Int = 23
fun filler24(): Int = 24
fun filler25(): Int = 25
fun filler26(): Int = 26
fun filler27(): Int = 27
fun filler28(): Int = 28
fun filler29(): Int = 29
fun filler30(): Int = 30
fun filler31(): Int = 31
fun filler32(): Int = 32
fun filler33(): Int = 33
fun filler34(): Int = 34
fun filler35(): Int = 35
fun filler36(): Int = 36
fun filler37(): Int = 37
fun filler38(): Int = 38
fun filler39(): Int = 39

// FILE: impl.kt
import kotlin.coroutines.*

inline fun <T> wrap(block: () -> T): T = block()

suspend fun leaf(x: Int): Int = x

class Impl : Api {
    override suspend fun list(type: String): List<String> {
        val n = wrap { leaf(type.length) }
        val m = leaf(n)
        return listOf(type, "$m")
    }
}

fun box(): String {
    var result: List<String>? = null
    suspend { Impl().list() }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == listOf("snapshot", "8")) "OK" else "FAIL $result"
}
