// A program that uses `ArrayDeque` also has the library's abstract collection classes. A list or a
// set still answers each member it inherits from them.

fun box(): String {
    val list = ArrayList<Int>()
    list.add(1)
    list.add(2)
    if (!list.contains(2)) return "contains"
    val deque = ArrayDeque<Int>()
    deque.add(3)
    if (deque.size != 1) return "deque size: ${deque.size}"
    if (!list.containsAll(listOf(1, 2))) return "containsAll"
    if (list.indexOf(2) != 1 || list.lastIndexOf(1) != 0) return "indexOf"

    list.add(4)
    if (list.size != 3 || list[2] != 4 || list.indexOf(4) != 2) return "add"
    if (!list.remove(4) || list.size != 2) return "remove"

    val set = HashSet<Int>()
    set.add(5)
    if (!set.contains(5) || !set.containsAll(listOf(5))) return "set contains"
    if (set.size != 1 || !set.remove(5) || !set.isEmpty()) return "set remove"

    if (!deque.contains(3) || !deque.containsAll(listOf(3))) return "deque contains"
    return "OK"
}
