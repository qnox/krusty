class Ctl(val words: List<String>) {
    fun counts(): Map<Int, Int> = words.groupingBy { word -> word.map { it }.size }.eachCount()
}

fun box(): String {
    val counts = Ctl(listOf("a", "bb", "c")).counts()
    return if (counts == mapOf(1 to 2, 2 to 1)) "OK" else counts.toString()
}
