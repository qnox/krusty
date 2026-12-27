// WITH_STDLIB

sealed class Segment {
    class Count(val n: Long) : Segment()
    class Row(val s: String) : Segment()
}

fun box(): String {
    val items: List<Segment> = listOf(Segment.Count(2), Segment.Row("a"), Segment.Count(3))
    val counts = items.asSequence().filterIsInstance<Segment.Count>().map { it.n }.toList()
    if (counts != listOf(2L, 3L)) return "counts: $counts"
    val rows = items.asSequence().filterIsInstance<Segment.Row>().map { it.s }.toList()
    if (rows != listOf("a")) return "rows: $rows"
    return "OK"
}
