// WITH_STDLIB
sealed interface Ticket {
    data class Text(val label: String) : Ticket
    data class Numeric(val value: Number) : Ticket
    data class Flag(val enabled: Boolean) : Ticket
    data object Absent : Ticket

    fun render(): String = when (this) {
        is Text -> label
        is Numeric -> value.toLong().let { wide ->
            if (wide.toDouble() == value) wide.toString() else value.toString()
        }
        is Flag -> enabled.toString()
        else -> "missing"
    }
}

fun box(): String {
    if (Ticket.Text("posted").render() != "posted") return "text"
    if (Ticket.Numeric(42L).render() != "42") return "number"
    if (Ticket.Flag(true).render() != "true") return "flag"
    if (Ticket.Absent.render() != "missing") return "remaining subtype"
    return "OK"
}
