// WITH_STDLIB
// MODULE: lib
package lib

enum class LibMode {
    OK,
    ALT,
}

fun interface LibParser<T> {
    fun parse(raw: String): T
}

class LibBox<T : Any>(
    private val parser: (String) -> T?,
    private val fallback: T? = null,
) {
    fun read(raw: String): T? = parser(raw) ?: fallback
}

class LibSamBox<T>(private val parser: LibParser<T>) {
    fun read(raw: String): T = parser.parse(raw)
}

// MODULE: main(lib)
import lib.*

fun parseLibOverloaded(raw: String): Int = raw.toInt()
fun parseLibOverloaded(a: Int, b: Int): Int = a + b

fun parseLibWithDefault(raw: String, radix: Int = 10): Int = raw.toInt(radix)

fun box(): String {
    val enumBox = LibBox(LibMode::valueOf)
    if (enumBox.read("OK") != LibMode.OK) return "FAIL enumBox"

    val overloadedBox = LibBox(::parseLibOverloaded)
    if (overloadedBox.read("15") != 15) return "FAIL overloadedBox"

    val defaultArgBox = LibBox(::parseLibWithDefault)
    if (defaultArgBox.read("21") != 21) return "FAIL defaultArgBox"

    val samEnum = LibSamBox(LibMode::valueOf)
    if (samEnum.read("ALT") != LibMode.ALT) return "FAIL samEnum"

    val samOverloaded = LibSamBox(::parseLibOverloaded)
    if (samOverloaded.read("6") != 6) return "FAIL samOverloaded"

    return "OK"
}
