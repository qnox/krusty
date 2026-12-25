fun box(): String {
    val list = ArrayList<Int>()
    list.ensureCapacity(100)
    if (list.size != 0) return "empty"
    for (i in 0 until 10) list.add(i)
    list.ensureCapacity(5)
    list.ensureCapacity(0)
    list.ensureCapacity(-1)
    list.ensureCapacity(Int.MIN_VALUE)
    list.ensureCapacity(1000)
    if (list.size != 10 || list[9] != 9 || list.sum() != 45) return "content ${list.size}"
    val it = list.iterator()
    it.next()
    list.ensureCapacity(100000)
    try {
        it.next()
        return "iterator survived"
    } catch (e: ConcurrentModificationException) {
    }
    return "OK"
}
