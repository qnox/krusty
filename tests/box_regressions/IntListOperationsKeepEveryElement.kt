// WITH_STDLIB

fun fill(n: Int): ArrayList<Int> {
    val xs = ArrayList<Int>()
    for (i in 0 until n) xs.add(i * 3)
    return xs
}

fun sum(xs: List<Int>): Int { var s = 0; for (i in xs.indices) s += xs[i]; return s }

fun box(): String {
    val xs = fill(10)
    if (xs.size != 10 || sum(xs) != 135) return "FAIL add/get ${xs.size} ${sum(xs)}"
    if (xs.set(2, 100) != 6 || xs[2] != 100) return "FAIL set"
    if (xs.removeAt(0) != 0 || xs[0] != 3 || xs.size != 9) return "FAIL removeAt"
    xs.add(1, 77)
    if (xs.take(3) != listOf(3, 77, 100)) return "FAIL add at: ${xs.take(3)}"
    if (xs.indexOf(77) != 1 || !xs.contains(100)) return "FAIL search"
    xs.addAll(listOf(1, 2, 3))
    if (xs.size != 13 || xs.last() != 3) return "FAIL addAll"
    xs.addAll(2, listOf(8, 9))
    if (xs[2] != 8 || xs[3] != 9 || xs.size != 15) return "FAIL addAll at"
    if (xs != xs.toList() || xs.hashCode() != xs.toList().hashCode()) return "FAIL equals/hash"
    val sorted = xs.sorted()
    if (sorted.first() != 1 || sorted.last() != 100) return "FAIL sorted"
    xs.remove(8)
    xs.removeAll(listOf(1, 2))
    if (xs.size != 12) return "FAIL remove ${xs.size}"
    xs.clear()
    xs.ensureCapacity(64)
    xs.trimToSize()
    if (xs.size != 0 || xs.isNotEmpty()) return "FAIL clear"
    for (i in 0 until 5) xs.add(i)
    if (sum(xs) != 10) return "FAIL after clear"
    xs.trimToSize()
    if (xs.size != 5 || sum(xs) != 10) return "FAIL trimToSize"

    // Another kind of element converts the list; the elements already in it survive.
    val mixed = ArrayList<Any?>()
    mixed.add(1)
    mixed.add(2)
    mixed.add("three")
    mixed.add(null)
    mixed.add(5)
    if (mixed.toString() != "[1, 2, three, null, 5]") return "FAIL mixed ${mixed}"
    val numbers = ArrayList<Number>()
    numbers.add(1)
    numbers.add(2L)
    numbers.add(3)
    if (numbers[0] != 1 || numbers[1] != 2L || numbers[2] != 3) return "FAIL numbers $numbers"
    val set = ArrayList<Any>()
    set.add(1)
    set[0] = "replaced"
    set.add(2)
    if (set.toString() != "[replaced, 2]") return "FAIL set conversion $set"
    val inserted = ArrayList<Any>()
    inserted.add(1)
    inserted.add(0, "first")
    if (inserted.toString() != "[first, 1]") return "FAIL add at conversion $inserted"

    // A list built by library code, copied and grown.
    val doubled = (1..20).map { it * 2 }.toMutableList()
    doubled.add(0)
    if (doubled.size != 21 || sum(doubled) != 420) return "FAIL map/toMutableList"
    val sub = doubled.subList(2, 5)
    if (sum(sub) != 24) return "FAIL subList"
    val it = doubled.listIterator()
    var seen = 0
    while (it.hasNext()) { seen += it.next() }
    if (seen != 420) return "FAIL iterator"
    return "OK"
}
