class Holder<S>(val rows: MutableList<List<S>>)

fun <T> firstRow(rows: MutableList<T>): T = rows[0]

fun <T> appendFirst(rows: MutableList<T>) {
    rows.add(rows[0])
}

fun grow(holder: Holder<*>): Int {
    appendFirst(holder.rows)
    return firstRow(holder.rows).size + holder.rows.size
}

fun box(): String {
    val holder = Holder(mutableListOf(listOf("a", "b")))
    return if (grow(holder) == 4) "OK" else "size"
}
