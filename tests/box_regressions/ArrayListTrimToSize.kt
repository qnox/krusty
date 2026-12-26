// Trimming spare capacity changes nothing a program can see but the modification count.
fun box(): String {
    val list = ArrayList<Int>(100)
    list.add(1)
    list.add(2)
    list.trimToSize()
    list.add(3)
    list.trimToSize()
    list.trimToSize()
    if (list.size != 3) return "size ${list.size}"
    if (list[0] != 1 || list[1] != 2 || list[2] != 3) return "elements $list"
    val empty = ArrayList<String>()
    empty.trimToSize()
    empty.add("x")
    if (empty != listOf("x")) return "empty $empty"
    val iterator = list.iterator()
    iterator.next()
    list.trimToSize()
    try {
        iterator.next()
        return "no ConcurrentModificationException"
    } catch (_: ConcurrentModificationException) {
    }
    return "OK"
}
