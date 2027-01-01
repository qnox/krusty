class Sink {
    val log = StringBuilder()

    fun fill(text: String) {
        log.append("filled ").append(text)
    }
}

class Description(val attributes: (Sink.() -> Unit)? = null)

fun describe(text: String?): Description = Description(text?.let { value -> { fill(value) } })

fun describeWithResult(text: String?): Description =
    Description(text?.let { value -> { fill(value + "!") } })

fun describeWithRun(text: String?): Description =
    Description(text?.run { { fill(length.toString()) } })

// What a returned lambda produces keeps its own type: the expected result only bounds it.
fun anyLength(text: String?): (() -> Any)? = text?.let { value -> { value.length } }

fun numberLength(text: String?): (() -> Number)? = text?.let { value -> { value.length } }

fun returnedLength(text: String?): (() -> Any)? {
    return text?.let { value -> { value.length } }
}

fun comparableLength(text: String?): (() -> Comparable<*>)? = text?.let { value -> { value.length > 1 } }

fun lengthOfReceiver(text: String): (() -> Any)? = with(text) { { length } }

fun plainCallLength(text: String): (() -> Any)? = text.let { value -> { value.length } }

fun nestedLength(text: String): (() -> (() -> Any))? = text.let { value -> { { value.length } } }

fun lengthOrText(text: String, length: Boolean): (() -> Any)? =
    text.let { value -> if (length) { { value.length } } else { { value } } }

fun labelledLength(text: String, length: Boolean): (() -> Any)? =
    text.let { value ->
        if (length) return@let { value.length }
        { value }
    }

fun longResult(text: String): (() -> Long)? = text.let { value -> { if (value == "") 0 else 1 } }

fun declaredLength(text: String): () -> Any = { text.length }

fun box(): String {
    val sink = Sink()
    val attributes = describe("text").attributes ?: return "Fail: no attributes"
    sink.attributes()
    if (sink.log.toString() != "filled text") return "Fail: ${sink.log}"
    if (describe(null).attributes != null) return "Fail: null input"
    val other = Sink()
    describeWithResult("x").attributes?.invoke(other)
    if (other.log.toString() != "filled x!") return "Fail: ${other.log}"
    val counted = Sink()
    describeWithRun("four").attributes?.invoke(counted)
    if (counted.log.toString() != "filled 4") return "Fail: ${counted.log}"
    val results =
        listOf(
            anyLength("a")?.invoke(),
            numberLength("ab")?.invoke(),
            returnedLength("abc")?.invoke(),
            comparableLength("abcd")?.invoke(),
            lengthOfReceiver("abcde")?.invoke(),
            plainCallLength("abcdef")?.invoke(),
            nestedLength("abcdefg")?.invoke()?.invoke(),
            lengthOrText("b", true)?.invoke(),
            lengthOrText("c", false)?.invoke(),
            labelledLength("d", true)?.invoke(),
            labelledLength("e", false)?.invoke(),
            longResult("f")?.invoke(),
            declaredLength("gh").invoke(),
        ).joinToString()
    if (results != "1, 2, 3, true, 5, 6, 7, 1, c, 1, e, 1, 2") return "Fail: $results"
    return "OK"
}
