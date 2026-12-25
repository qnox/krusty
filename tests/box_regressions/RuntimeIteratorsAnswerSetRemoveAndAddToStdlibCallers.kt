// WITH_STDLIB
// A runtime-made `MutableIterator` is driven by stdlib code that is linked into the program:
// `sortWith` replaces through `ListIterator.set`, and `removeAll` removes through `remove`, over a
// list's and a map's `values` iterator alike.
fun box(): String {
    val numbers = arrayListOf(5, 3, 9, 1, 7)
    numbers.sortWith(compareBy { it })
    if (numbers != listOf(1, 3, 5, 7, 9)) return "sort: $numbers"

    numbers.removeAll { it > 5 }
    if (numbers != listOf(1, 3, 5)) return "list removeAll: $numbers"

    val running: MutableMap<String, Int> = hashMapOf("a" to 1, "b" to 2, "c" to 3, "d" to 4)
    running.values.removeAll { it % 2 == 0 }
    if (running.keys.sorted() != listOf("a", "c")) return "values removeAll: ${running.keys.sorted()}"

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
