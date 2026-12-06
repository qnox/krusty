import kotlin.time.DurationUnit

private fun earlier(first: Comparable<DurationUnit>, second: DurationUnit): Boolean =
    first.compareTo(second) < 0

fun box(): String {
    val first = DurationUnit.valueOf("MILLISECONDS")
    val second = DurationUnit.entries.first { it.name == "SECONDS" }
    if (!earlier(first, second)) return "enum comparison"
    if (DurationUnit.values().size != DurationUnit.entries.size) return "enum entries"
    return "OK"
}
