import kotlin.enums.EnumEntries
import kotlin.enums.enumEntries

inline fun <reified T : Enum<T>> mk(): () -> EnumEntries<T> = { enumEntries<T>() }

enum class Ver { A, B }

fun box(): String {
    val entries = mk<Ver>()()
    return if (entries.toList() == listOf(Ver.A, Ver.B)) "OK" else "FAIL: $entries"
}
