private fun normalize(input: String): String = input.uppercase()

private fun state(input: String?): String =
    when (input) {
        "o", "k" -> normalize(input)
        null -> "-"
        else -> input
    }

fun box(): String {
    check(state("o") == "O")
    check(state("k") == "K")
    check(state("pass") == "pass")
    check(state(null) == "-")
    return "OK"
}
