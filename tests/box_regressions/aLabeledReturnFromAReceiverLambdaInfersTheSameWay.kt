class Source(val rows: List<String>?)

fun read(source: Source): List<String> =
    source.let { s ->
        val rows = s.rows ?: return@let emptyList()
        rows.map { it.trim() }
    }

fun box(): String {
    if (read(Source(null)) != emptyList<String>()) return "FAIL: absent"
    if (read(Source(listOf(" a "))) != listOf("a")) return "FAIL: present"
    return "OK"
}
