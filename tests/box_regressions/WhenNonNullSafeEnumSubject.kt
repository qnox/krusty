enum class Mode { A, B }
class Selection(val mode: Mode, val value: String)

private fun choose(selection: Selection?): String =
    when (selection?.mode) {
        Mode.A -> selection.value
        Mode.B -> selection.value.lowercase()
        null -> "-"
    }

class Flagged(val enabled: Boolean, val value: String)

private fun flagged(input: Flagged?): String =
    when (input?.enabled) {
        true -> input.value
        false -> input.value.lowercase()
        null -> "-"
    }

fun box(): String {
    check(choose(Selection(Mode.A, "O")) == "O")
    check(choose(Selection(Mode.B, "K")) == "k")
    check(choose(null) == "-")
    check(flagged(Flagged(true, "O")) == "O")
    check(flagged(Flagged(false, "K")) == "k")
    check(flagged(null) == "-")
    return "OK"
}
