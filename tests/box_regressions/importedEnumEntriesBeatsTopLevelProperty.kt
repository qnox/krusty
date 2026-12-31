import Shade.entries

enum class Shade { LIGHT, DARK }

val entries = "top-level"

fun box(): String {
    // An explicit import outranks a property declared in the same package.
    val found: List<Shade> = entries
    if (found.size != 2) return "size"
    if (entries.first() != Shade.LIGHT) return "first"
    return "OK"
}
