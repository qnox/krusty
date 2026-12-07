private fun <T> Array<T>.declaredSize(): Int = this.size

private fun Any.narrowedSize(): Int {
    if (this is Array<*>) return size
    if (this is IntArray) return size
    if (this is String) return length
    return -1
}

fun box(): String {
    val array = arrayOf("a", "b", "c")
    if (array.declaredSize() != 3) return "generic array"
    if (array.narrowedSize() != 3) return "smart-cast reference array"
    if (intArrayOf(1, 2).narrowedSize() != 2) return "smart-cast primitive array"
    if ("abc".narrowedSize() != 3) return "smart-cast string"
    if (17.narrowedSize() != -1) return "non-matching receiver"
    return "OK"
}
