fun box(): String {
    val box: Any = 1000
    val list = ArrayList<Any>()
    list.add(box)
    return if (list[0] === box) "same box" else "new box"
}
