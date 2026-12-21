// A capacity hint changes nothing a program can see: the elements, their order and the size stay.
fun box(): String {
    val list = ArrayList<Int>()
    list.ensureCapacity(100)
    list.add(1)
    list.ensureCapacity(0)
    list.ensureCapacity(2)
    list.add(2)
    list.ensureCapacity(1000)
    list.add(3)
    if (list.size != 3) return "size ${list.size}"
    if (list[0] != 1 || list[1] != 2 || list[2] != 3) return "elements $list"
    return "OK"
}
