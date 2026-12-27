// A default value an interface declares over many lines in another file leaves the line count of
// the implementing file alone: the source map there stays `1#1,<its own lines>`. The JVM e2e
// `override_default_line_count_e2e` pins that map against kotlinc.
// FILE: api.kt
interface Api {
    fun list(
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
inline fun <T> wrap(block: () -> T): T = block()

fun leaf(x: Int): Int = x

class Impl : Api {
    override fun list(type: List<Int>): List<String> {
        val n = wrap { leaf(type.size) }
        val m = leaf(n)
        return listOf("$m")
    }
}

fun box(): String {
    val result = Impl().list()
    return if (result == listOf("60")) "OK" else "FAIL $result"
}
