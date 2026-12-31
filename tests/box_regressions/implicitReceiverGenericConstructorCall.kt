// WITH_STDLIB
interface Bar {
    val items: List<String>
}

val List<Bar>.joinedItems
    get() = flatMapTo(LinkedHashSet(), Bar::items).joinToString(",")

private class BarImpl(override val items: List<String>) : Bar

fun box(): String {
    val got = listOf<Bar>(BarImpl(listOf("a", "b")), BarImpl(listOf("b", "c"))).joinedItems
    return if (got == "a,b,c") "OK" else "FAIL: $got"
}
