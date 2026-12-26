import kotlin.enums.enumEntries

enum class Choice {
    ALPHA,
    BETA,
}

object Marker {
    override fun toString(): String = "Marker"
}

class LateinitHolder {
    lateinit var prop: String

    fun logInitState(sb: StringBuilder, initialize: Boolean) {
        if (initialize) {
            prop = "ready"
        }
        sb.appendLine(::prop.isInitialized)
    }
}

inline fun <reified T : Enum<T>> appendReifiedEnum(sb: StringBuilder) {
    sb.appendLine(enumValues<T>().size)
    sb.appendLine(enumEntries<T>().size)
}

fun appendAll(
    sb: StringBuilder,
    fn: () -> String,
    highArity: (
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
    ) -> String,
    flag: Boolean,
) {
    var counter = 1
    var text = "v0"
    val mutate = {
        counter++
        text = "v1"
    }
    mutate()
    sb.appendLine(counter)
    sb.appendLine(text)
    sb.appendLine(Choice.ALPHA)
    sb.appendLine(Marker)
    sb.appendLine(Choice.valueOf("BETA"))
    sb.appendLine(enumValues<Choice>().size)
    sb.appendLine(enumEntries<Choice>().size)
    sb.appendLine(Choice.entries.size)
    sb.appendLine(fn())
    sb.appendLine(
        highArity(
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
            13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
        ),
    )
    sb.appendLine(arrayOfNulls<String>(2).size)
    sb.appendLine(listOf({ 42 }).size)
    appendReifiedEnum<Choice>(sb)

    lateinit var localLate: String
    if (flag) {
        localLate = "set"
    }
    sb.appendLine(localLate)

    lateinit var uninitializedLate: String
    try {
        sb.appendLine(uninitializedLate)
    } catch (_: RuntimeException) {
        sb.appendLine("caught")
    }
}

fun box(): String {
    val sb = StringBuilder()
    LateinitHolder().apply {
        logInitState(sb, false)
        logInitState(sb, true)
    }
    val highArity: (
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
    ) -> String = { a, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, w ->
        "${a + w}"
    }
    appendAll(sb, { "fn" }, highArity, true)
    val expected = listOf(
        "false",
        "true",
        "2",
        "v1",
        "ALPHA",
        "Marker",
        "BETA",
        "2",
        "2",
        "2",
        "fn",
        "24",
        "2",
        "1",
        "2",
        "2",
        "set",
        "caught",
        "",
    ).joinToString("\n")
    val actual = sb.toString()
    return if (actual == expected) "OK" else "Fail:\n$actual"
}
