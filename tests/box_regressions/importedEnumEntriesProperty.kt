import Color.entries
import Color.entries as colors
import Color.valueOf

enum class Color { RED, GREEN, BLUE }

fun box(): String {
    // `entries` is the enum's synthetic property; importing it names that property.
    if (entries.size != 3) return "entries"
    if (colors.map { it.name }.joinToString() != "RED, GREEN, BLUE") return "alias"
    if (valueOf("GREEN") != Color.GREEN) return "valueOf"
    return "OK"
}
