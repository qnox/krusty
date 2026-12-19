import kotlin.enums.enumEntries

enum class Color { RED, GREEN }

@OptIn(ExperimentalStdlibApi::class)
fun listed(): String = enumEntries<Color>().toString()

fun box(): String = if (listed() == "[RED, GREEN]") "OK" else listed()
