// `RandomAccess` is a marker with no members: an `ArrayList` and the list `listOf` makes wear it,
// while an `ArrayDeque` and a set do not.
fun box(): String {
    val arrayList: Any = ArrayList<String>()
    if (arrayList !is RandomAccess) return "fail array list"
    val built: Any = listOf(1, 2)
    if (built !is RandomAccess) return "fail list"
    val deque: Any = ArrayDeque<String>()
    if (deque is RandomAccess) return "fail deque"
    val set: Any = setOf(1)
    if (set is RandomAccess) return "fail set"
    return "OK"
}
