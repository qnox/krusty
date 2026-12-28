class Sink {
    val log = StringBuilder()

    fun fill(text: String) {
        log.append("[").append(text).append("]")
    }
}

class Description(val attributes: (Sink.() -> Unit)? = null)

class Measure(val measure: (String) -> Int)

fun <T, R> T.convert(convert: (T) -> R): R = convert(this)

class Holder(val text: String) {
    fun <R> open(block: (String) -> R): R = block(text)

    fun described() = Description(open { value -> { fill(value) } })
}

fun safeCall(text: String?) = Description(text?.let { value -> { fill(value) } })

fun plainCall(text: String) = Description(text.let { value -> { fill(value) } })

fun implicitParameter(text: String) = Description(text.let { { fill(it) } })

fun afterAStatement(text: String) =
    Description(
        text.let { value ->
            val twice = value + value
            { fill(twice) }
        },
    )

fun nestedCalls(text: String) = Description(text.let { a -> a.let { b -> { fill(a + b) } } })

fun namedArgument(text: String?) = Description(attributes = text?.let { value -> { fill(value) } })

fun ownExtension(text: String) = Description(text.convert { value -> { fill(value) } })

fun withoutReceiver(text: String) = Description(run { { fill(text) } })

fun withAReceiver(text: String) = Description(with(text) { { fill(text) } })

fun returnedParameter(text: String) = Measure(text.let { value -> { other -> value.length + other.length } })

fun returnedIt(text: String) = Measure(text.let { value -> { it.length - value.length } })

fun conditional(text: String, twice: Boolean) =
    Description(text.let { value -> if (twice) { { fill(value + value) } } else { { fill(value) } } })

fun labelledReturn(text: String, twice: Boolean) =
    Description(
        text.let { value ->
            if (twice) return@let { fill(value + value) }
            { fill(value) }
        },
    )

fun runOnASafeCall(text: String?) = Description(text?.run { { fill(length.toString()) } })

val property = Description("p".let { value -> { fill(value) } })

fun written(description: Description): String {
    val sink = Sink()
    description.attributes?.invoke(sink)
    return sink.log.toString()
}

fun box(): String {
    val texts =
        written(safeCall("a")) + written(safeCall(null)) + written(plainCall("b")) +
            written(implicitParameter("c")) + written(afterAStatement("d")) + written(nestedCalls("e")) +
            written(namedArgument("f")) + written(ownExtension("g")) + written(withoutReceiver("h")) +
            written(withAReceiver("i")) + written(Holder("j").described()) + written(property) +
            written(conditional("k", true)) + written(conditional("l", false)) +
            written(labelledReturn("m", true)) + written(labelledReturn("n", false)) +
            written(runOnASafeCall("four"))
    if (texts != "[a][b][c][dd][ee][f][g][h][i][j][p][kk][l][mm][n][4]") return "Fail: $texts"
    val lengths = returnedParameter("ab").measure("cde") * 10 + returnedIt("ab").measure("cde")
    if (lengths != 51) return "Fail: $lengths"
    return "OK"
}
