// WITH_STDLIB

fun fill(n: Int): ArrayList<Long> {
    val xs = ArrayList<Long>()
    for (i in 0 until n) xs.add(i * 3L + 5_000_000_000L)
    return xs
}

fun sum(xs: List<Long>): Long { var s = 0L; for (i in xs.indices) s += xs[i]; return s }

fun box(): String {
    val big = 5_000_000_000L
    val xs = fill(10)
    if (xs.size != 10 || sum(xs) != 135L + 10 * big) return "FAIL add/get ${xs.size} ${sum(xs)}"
    if (xs.set(2, 100L) != 6L + big || xs[2] != 100L) return "FAIL set"
    if (xs.removeAt(0) != big || xs[0] != 3L + big || xs.size != 9) return "FAIL removeAt"
    xs.add(1, 77L)
    if (xs.take(3) != listOf(3L + big, 77L, 100L)) return "FAIL add at: ${xs.take(3)}"
    if (xs.indexOf(77L) != 1 || !xs.contains(100L)) return "FAIL search"
    xs.addAll(listOf(1L, 2L, 3L))
    if (xs.size != 13 || xs.last() != 3L) return "FAIL addAll"
    xs.addAll(2, listOf(8L, 9L))
    if (xs[2] != 8L || xs[3] != 9L || xs.size != 15) return "FAIL addAll at"
    if (xs != xs.toList() || xs.hashCode() != xs.toList().hashCode()) return "FAIL equals/hash"
    val sorted = xs.sorted()
    if (sorted.first() != 1L || sorted.last() != xs.maxOrNull() || sorted.size != xs.size) return "FAIL sorted"
    xs.remove(8L)
    xs.removeAll(listOf(1L, 2L))
    if (xs.size != 12) return "FAIL remove ${xs.size}"
    xs.ensureCapacity(100)
    xs.trimToSize()
    if (xs.size != 12) return "FAIL trim"
    xs.clear()
    if (xs.size != 0 || xs.isNotEmpty()) return "FAIL clear"
    for (i in 0 until 5) xs.add(i.toLong() shl 40)
    if (sum(xs) != 10L shl 40) return "FAIL after clear"

    // Another kind of element converts the list; the elements already in it survive.
    val mixed = ArrayList<Any?>()
    mixed.add(1L)
    mixed.add(2L)
    mixed.add("three")
    mixed.add(null)
    mixed.add(5L)
    if (mixed.toString() != "[1, 2, three, null, 5]") return "FAIL mixed ${mixed}"
    val numbers = ArrayList<Number>()
    numbers.add(1L)
    numbers.add(2)
    numbers.add(3L)
    if (numbers[0] != 1L || numbers[1] != 2 || numbers[2] != 3L) return "FAIL numbers $numbers"
    val set = ArrayList<Any>()
    set.add(1L)
    set[0] = "replaced"
    set.add(2L)
    if (set.toString() != "[replaced, 2]") return "FAIL set conversion $set"
    val inserted = ArrayList<Any>()
    inserted.add(1L)
    inserted.add(0, "first")
    if (inserted.toString() != "[first, 1]") return "FAIL add at conversion $inserted"
    val ints = ArrayList<Any>()
    ints.add(1)
    ints.add(2L)
    if (ints.toString() != "[1, 2]" || ints[0] != 1 || ints[1] != 2L) return "FAIL int then long $ints"

    // A list built by library code, copied and grown.
    val doubled = (1..20).map { it * 2L }.toMutableList()
    doubled.add(0L)
    if (doubled.size != 21 || sum(doubled) != 420L) return "FAIL map/toMutableList"
    val sub = doubled.subList(2, 5)
    if (sum(sub) != 24L) return "FAIL subList"
    val it = doubled.listIterator()
    var seen = 0L
    while (it.hasNext()) { seen += it.next() }
    if (seen != 420L) return "FAIL iterator"
    return "OK"
}
