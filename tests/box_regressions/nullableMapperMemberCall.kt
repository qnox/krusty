class Lookup {
    fun <T> query(map: (Int) -> T): T? = map(0)

    fun <T> queryWithFallback(map: (Int) -> T, fallback: (Int) -> T): T = map(0)
}

fun nullableMapper(row: Int): String? = if (row == 0) null else "filled"

fun contextual(lookup: Lookup): String? = lookup.query(::nullableMapper)

fun inferred(lookup: Lookup) = lookup.query(::nullableMapper)

fun <T> unusedFallback(row: Int): T = error("unused fallback: $row")

fun chained(lookup: Lookup) = lookup.queryWithFallback(::nullableMapper, ::unusedFallback)

fun textMapper(row: Int): String = "value:$row"

fun numberMapper(row: Int): Int = row

fun joined(lookup: Lookup): Any = lookup.queryWithFallback(::textMapper, ::numberMapper)

fun box(): String {
    val lookup = Lookup()
    if (contextual(lookup) != null || inferred(lookup) != null || chained(lookup) != null) {
        return "unexpected value"
    }
    return if (joined(lookup) == "value:0") "OK" else "missing joined result"
}
