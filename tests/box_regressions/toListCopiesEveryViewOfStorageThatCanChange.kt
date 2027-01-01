// `toList()` answers a snapshot: a later change of the receiver, or of the storage a read-only
// view of it reads, never shows in the result.
val failures = mutableListOf<String>()

fun check(name: String, snapshot: List<Int>, expected: List<Int>) {
    if (snapshot != expected) failures.add("$name: $snapshot")
}

// A reference to a vararg function hands it the program's own array (Kotlin before 2.5).
fun build(f: (Array<out Int>) -> List<Int>, elements: Array<out Int>): List<Int> = f(elements)

fun box(): String {
    val array = arrayOf(1, 2, 3)
    val ofArray = array.asList().toList()
    array[0] = 9
    check("Array.asList", ofArray, listOf(1, 2, 3))

    val ints = intArrayOf(1, 2, 3)
    val ofInts = ints.asList().toList()
    ints[0] = 9
    check("IntArray.asList", ofInts, listOf(1, 2, 3))

    val handed = arrayOf(1, 2, 3)
    val ofHanded = build(::listOf, handed).toList()
    handed[0] = 9
    check("reference to listOf", ofHanded, listOf(1, 2, 3))

    val grown = mutableListOf(1, 2, 3)
    val readOnlyView: List<Int> = grown
    val ofView = readOnlyView.toList()
    val ofReversed = grown.asReversed().toList()
    val ofReadOnlyReversed = readOnlyView.asReversed().toList()
    val ofSubList = grown.subList(0, 2).toList()
    val ofReadOnlySubList = readOnlyView.subList(0, 2).toList()
    val ofIterable = (grown as Iterable<Int>).toList()
    val ofSnapshotSubList = ofView.subList(0, 2).toList()
    grown[0] = 9
    grown.add(4)
    check("List view of a MutableList", ofView, listOf(1, 2, 3))
    check("asReversed", ofReversed, listOf(3, 2, 1))
    check("read-only asReversed", ofReadOnlyReversed, listOf(3, 2, 1))
    check("subList", ofSubList, listOf(1, 2))
    check("read-only subList", ofReadOnlySubList, listOf(1, 2))
    check("Iterable", ofIterable, listOf(1, 2, 3))
    check("subList of a snapshot", ofSnapshotSubList, listOf(1, 2))

    var inside: List<Int> = emptyList()
    val built = buildList {
        add(1)
        add(2)
        inside = toList()
        add(3)
    }
    check("inside buildList", inside, listOf(1, 2))
    check("buildList", built.toList(), listOf(1, 2, 3))

    val map = mutableMapOf(1 to 10, 2 to 20)
    val ofKeys = map.keys.toList()
    val ofValues = map.values.toList()
    map[3] = 30
    map[1] = 11
    check("map keys", ofKeys, listOf(1, 2))
    check("map values", ofValues, listOf(10, 20))

    val set = mutableSetOf(1, 2)
    val ofSet = set.toList()
    set.add(3)
    check("set", ofSet, listOf(1, 2))

    val deque = ArrayDeque(listOf(1, 2, 3))
    val ofDeque = deque.toList()
    deque.removeFirst()
    check("ArrayDeque", ofDeque, listOf(1, 2, 3))

    val twice = ofView.toList()
    check("snapshot of a snapshot", twice, listOf(1, 2, 3))

    return if (failures.isEmpty()) "OK" else failures.joinToString("; ")
}
