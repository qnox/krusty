// WITH_STDLIB

enum class Mode {
    OK,
    ALT,
}

fun interface Parser<T> {
    fun parse(raw: String): T
}

class Box<T : Any>(
    private val parser: (String) -> T?,
    private val fallback: T? = null,
) {
    fun read(raw: String): T? = parser(raw) ?: fallback
}

class SamBox<T>(private val parser: Parser<T>) {
    fun read(raw: String): T = parser.parse(raw)
}

class Outer {
    class Box<T : Any>(private val parser: (String) -> T?) {
        fun read(raw: String): T? = parser(raw)
    }

    class SamBox<T>(private val parser: Parser<T>) {
        fun read(raw: String): T = parser.parse(raw)
    }
}

open class Preferences {
    open inner class OptionalPreference<T : Any>(
        private val parse: (String) -> T?,
    ) {
        fun read(raw: String): T? = parse(raw)
    }

    open inner class MandatoryPreference<T : Any>(
        private val parse: (String) -> T?,
        private val defaultValue: T,
    ) : OptionalPreference<T>(parse) {
        fun readOrDefault(raw: String): T = read(raw) ?: defaultValue
    }

    inner class SamInner<T>(private val parser: Parser<T>) {
        fun read(raw: String): T = parser.parse(raw)
    }
}

class AppPreferences : Preferences() {
    companion object {
        val MODE = AppPreferences().OptionalPreference(Mode::valueOf)
        val COUNT = AppPreferences().MandatoryPreference(String::toIntOrNull, 7)
    }
}

fun parseIntLocal(raw: String): Int = raw.toInt()

fun parseOverloaded(raw: String): Int = raw.toInt()
fun parseOverloaded(x: Int, y: Int): Int = x + y

fun parseWithDefault(raw: String, radix: Int = 10): Int = raw.toInt(radix)

fun box(): String {
    val enumBox = Box(Mode::valueOf)
    if (enumBox.read("OK") != Mode.OK) return "FAIL enumBox"

    val topBox = Box(::parseIntLocal)
    if (topBox.read("42") != 42) return "FAIL topBox"

    val overloadedBox = Box(::parseOverloaded)
    if (overloadedBox.read("9") != 9) return "FAIL overloadedBox"

    val defaultArgBox = Box(::parseWithDefault)
    if (defaultArgBox.read("12") != 12) return "FAIL defaultArgBox"

    val stdlibBox = Box(String::toBooleanStrictOrNull)
    if (stdlibBox.read("true") != true || stdlibBox.read("x") != null) return "FAIL stdlibBox"

    val samEnum = SamBox(Mode::valueOf)
    if (samEnum.read("ALT") != Mode.ALT) return "FAIL samEnum"

    val samOverloaded = SamBox(::parseOverloaded)
    if (samOverloaded.read("5") != 5) return "FAIL samOverloaded"

    val qualifiedEnum = Outer.Box(Mode::valueOf)
    if (qualifiedEnum.read("OK") != Mode.OK) return "FAIL qualifiedEnum"

    val qualifiedOverloaded = Outer.Box(::parseOverloaded)
    if (qualifiedOverloaded.read("3") != 3) return "FAIL qualifiedOverloaded"

    val qualifiedSam = Outer.SamBox(::parseOverloaded)
    if (qualifiedSam.read("8") != 8) return "FAIL qualifiedSam"

    if (AppPreferences.MODE.read("OK") != Mode.OK) return "FAIL prefMode"
    if (AppPreferences.COUNT.readOrDefault("bad") != 7) return "FAIL prefCountDefault"
    if (AppPreferences.COUNT.readOrDefault("11") != 11) return "FAIL prefCount"

    val appOptional = AppPreferences().OptionalPreference(String::toIntOrNull)
    if (appOptional.read("23") != 23 || appOptional.read("bad") != null) return "FAIL appOptional"

    val appSam = AppPreferences().SamInner(::parseOverloaded)
    if (appSam.read("17") != 17) return "FAIL appSam"

    return "OK"
}
