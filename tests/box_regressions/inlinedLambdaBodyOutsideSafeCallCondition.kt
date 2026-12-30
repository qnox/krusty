class Entry(val id: String)

fun pick(entries: List<Entry>, wanted: String): String? =
    entries
        .firstOrNull { entry ->
            entry.id
                .lowercase()
                .trimEnd('s') == wanted
        }?.id

fun pickOrEmpty(entries: List<Entry>, wanted: String): String =
    entries
        .firstOrNull { entry ->
            entry.id
                .lowercase()
                .trimEnd('s') == wanted
        }?.id ?: ""

fun box(): String {
    val entries = listOf(Entry("Alphas"), Entry("Betas"))
    val found = pick(entries, "beta")
    if (found != "Betas") return "pick=$found"
    val missing = pick(entries, "gamma")
    if (missing != null) return "missing=$missing"
    val orEmpty = pickOrEmpty(entries, "alpha")
    if (orEmpty != "Alphas") return "pickOrEmpty=$orEmpty"
    return "OK"
}
