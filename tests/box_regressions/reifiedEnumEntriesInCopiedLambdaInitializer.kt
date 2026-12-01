import kotlin.enums.EnumEntries
import kotlin.enums.enumEntries

inline fun <reified T : Enum<T>> contains(): (String) -> Boolean =
    { name: String -> enumEntries<T>().any { it.name == name } }

enum class Ver(val releaseName: String) { A("a"), B("b") }

class Holder { val has = contains<Ver>() }

fun box(): String = if (Holder().has("B") && !Holder().has("C")) "OK" else "FAIL"
