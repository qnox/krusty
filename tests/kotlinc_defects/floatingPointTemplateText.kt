private const val foldedInitializer = "${1e-5}"

fun box(): String {
    val template = "${1e-5}"
    val concatenation = "" + 1e-5
    val conversion = (1e-5).toString()
    if (foldedInitializer != "1.0E-5") return "initializer: $foldedInitializer"
    if (concatenation != template || conversion != template) {
        return "template: $template, concatenation: $concatenation, conversion: $conversion"
    }
    return template
}
