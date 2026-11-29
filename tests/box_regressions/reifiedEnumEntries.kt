import kotlin.enums.enumEntries

// `enumEntries<T>()` with a reified `T` reads the entries of whichever enum the call is inlined
// for: the declared order, and a type argument that is not written out at the call.
enum class Color { RED, GREEN, BLUE }

enum class Size { SMALL, LARGE }

inline fun <reified T : Enum<T>> all() = enumEntries<T>()

inline fun <reified T : Enum<T>> names(): String = enumEntries<T>().joinToString(",") { it.name }

fun box(): String {
    val colors = all<Color>()
    if (colors.toList() != listOf(Color.RED, Color.GREEN, Color.BLUE)) return "Fail colors: $colors"
    val sizes = all<Size>()
    if (sizes.size != 2 || sizes[1] != Size.LARGE) return "Fail sizes: $sizes"
    if (names<Color>() != "RED,GREEN,BLUE") return "Fail names: ${names<Color>()}"
    if (names<Size>() != "SMALL,LARGE") return "Fail names: ${names<Size>()}"
    return "OK"
}
