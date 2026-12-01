fun attempt(index: Int?): String {
    val list = ArrayList<Int>()
    list.add(1)
    list.add(2)
    list.add(3)
    val range = (list as List<Int>).subList(0, 2)
    val answer = try {
        if (index == null) list.addAll(range) else list.addAll(index, range)
        "inserted"
    } catch (e: ConcurrentModificationException) {
        "raised"
    }
    return "$answer $list"
}

fun box(): String = attempt(null) + "; " + attempt(1)
