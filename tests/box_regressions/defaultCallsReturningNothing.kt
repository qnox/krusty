enum class DefaultChoice { FIRST, SECOND }

fun failDefault(): Nothing = error("explicit failure")

fun defaultFromIf(flag: Boolean, text: String = if (flag) "OK" else failDefault()): String = text

fun defaultFromWhen(
    choice: DefaultChoice,
    value: Int = when (choice) { DefaultChoice.FIRST -> 1; DefaultChoice.SECOND -> 2 },
): Int = value

inline fun inlineDefaultFromWhen(
    choice: DefaultChoice,
    value: Int = when (choice) { DefaultChoice.FIRST -> 1; DefaultChoice.SECOND -> 2 },
): Int = value

class DefaultConstructor(flag: Boolean, val text: String = if (flag) "OK" else failDefault())

fun box(): String {
    if (defaultFromWhen(DefaultChoice.SECOND) != 2 || DefaultConstructor(true).text != "OK") return "default"
    return try {
        defaultFromIf(false)
    } catch (failure: IllegalStateException) {
        if (failure.message != "explicit failure") return "exception message"
        defaultFromIf(true)
    }
}
