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

fun box(): String {
    val sink = Sink()
    val attributes = describe("text").attributes ?: return "Fail: no attributes"
    sink.attributes()
    if (sink.log.toString() != "filled text") return "Fail: ${sink.log}"
    if (describe(null).attributes != null) return "Fail: null input"
    val other = Sink()
    describeWithResult("x").attributes?.invoke(other)
    if (other.log.toString() != "filled x!") return "Fail: ${other.log}"
    return "OK"
}
