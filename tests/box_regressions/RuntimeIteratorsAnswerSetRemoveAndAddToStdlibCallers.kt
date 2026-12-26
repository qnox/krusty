// WITH_STDLIB
// A runtime-made `MutableIterator` is driven by stdlib code that is linked into the program:
// `sortWith` replaces through `ListIterator.set`, and `removeAll` removes through `remove`; a map's `values`
// iterator removes alike.
fun box(): String {
    val numbers = arrayListOf(5, 3, 9, 1, 7)
    numbers.sortWith(compareBy { it })
    if (numbers != listOf(1, 3, 5, 7, 9)) return "sort: $numbers"

    numbers.removeAll { it > 5 }
    if (numbers != listOf(1, 3, 5)) return "list removeAll: $numbers"

    val running = hashMapOf("a" to 1, "b" to 2, "c" to 3, "d" to 4)
    val values = running.values.iterator()
    while (values.hasNext()) {
        if (values.next() % 2 == 0) values.remove()
    }
    if (running.keys.sorted() != listOf("a", "c")) return "values remove: ${running.keys.sorted()}"

    val it = numbers.listIterator()
    it.next()
    it.add(2)
    it.next()
    it.set(30)
    it.next()
    it.remove()
    if (numbers != listOf(1, 2, 30)) return "listIterator: $numbers"
    return "OK"
}
