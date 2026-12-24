// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the bug is in the JVM-only line count that feeds the source map and the
// continuation's debug metadata (`l`/`nl`). Native and Wasm have neither, and their KLIB lanes
// decline this program for a different, unrelated reason ("a suspend function that suspends"),
// so it cannot show the regression there.
// A default value an interface declares over many lines in another file leaves the line count of
// the implementing file alone: the source map there stays `1#1,<its own lines>`, and the inlined
// suspension point resumes on that file's own line (`nl`).
// FILE: api.kt
interface Api {
    suspend fun list(
        type: List<Int> = listOf(
        0,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        10,
        11,
        12,
        13,
        14,
        15,
        16,
        17,
        18,
        19,
        20,
        21,
        22,
        23,
        24,
        25,
        26,
        27,
        28,
        29,
        30,
        31,
        32,
        33,
        34,
        35,
        36,
        37,
        38,
        39,
        40,
        41,
        42,
        43,
        44,
        45,
        46,
        47,
        48,
        49,
        50,
        51,
        52,
        53,
        54,
        55,
        56,
        57,
        58,
        59,
        ),
    ): List<String>
}

// FILE: impl.kt
import kotlin.coroutines.*

inline fun <T> wrap(block: () -> T): T = block()

suspend fun leaf(x: Int): Int = x

class Impl : Api {
    override suspend fun list(type: List<Int>): List<String> {
        val n = wrap { leaf(type.size) }
        val m = leaf(n)
        return listOf("$m")
    }
}

fun box(): String {
    var result: List<String>? = null
    suspend { Impl().list() }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == listOf("60")) "OK" else "FAIL $result"
}
