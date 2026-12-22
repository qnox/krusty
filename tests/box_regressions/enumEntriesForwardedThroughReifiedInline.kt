import kotlin.enums.enumEntries

enum class Color { RED, GREEN }

@OptIn(ExperimentalStdlibApi::class)
inline fun <reified T : Enum<T>> listed(): String = enumEntries<T>().toString()

fun box(): String = if (listed<Color>() == "[RED, GREEN]") "OK" else listed<Color>()
