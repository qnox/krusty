class Lookup {
    fun <T> query(map: (Int) -> T): T? = map(0)

    fun <T> queryWithFallback(map: (Int) -> T, fallback: (Int) -> T): T = map(0)

    fun <T> transform(seed: () -> T, map: (T) -> String): String = map(seed())
}

fun nullableMapper(row: Int): String? = if (row == 0) null else "filled"

fun contextual(lookup: Lookup): String? = lookup.query(::nullableMapper)

fun inferred(lookup: Lookup) = lookup.query(::nullableMapper)

fun <T> unusedFallback(row: Int): T = error("unused fallback: $row")

fun chained(lookup: Lookup) = lookup.queryWithFallback(::nullableMapper, ::unusedFallback)

fun textMapper(row: Int): String = "value:$row"

fun numberMapper(row: Int): Int = row

fun joined(lookup: Lookup): Any = lookup.queryWithFallback(::textMapper, ::numberMapper)

fun joinedInferred(lookup: Lookup) = lookup.queryWithFallback(::textMapper, ::numberMapper)

fun joinedInferredReversed(lookup: Lookup) = lookup.queryWithFallback(::numberMapper, ::textMapper)

fun joinedInferredNamed(lookup: Lookup) =
    lookup.queryWithFallback(map = ::textMapper, fallback = ::numberMapper)

fun stringSeed(): String = "seed"

fun useSeed(seed: String): String = seed

fun useSeed(seed: Int): String = "wrong overload: $seed"

fun box(): String {
    val lookup = Lookup()
    if (contextual(lookup) != null || inferred(lookup) != null || chained(lookup) != null) {
        return "unexpected value"
    }
    if (joined(lookup) != "value:0") return "missing contextual joined result"
    if (joinedInferred(lookup) != "value:0") return "missing inferred joined result"
    if (joinedInferredReversed(lookup) != 0) return "missing reversed joined result"
    if (joinedInferredNamed(lookup) != "value:0") return "missing named joined result"
    if (lookup.transform(::stringSeed, ::useSeed) != "seed") {
        return "missing reference input binding"
    }
    return "OK"
}
