// `chunked` and `windowed` of a list run the library's `windowedIterator`, whose body builds its
// iterator with a suspend lambda.
fun box(): String {
    val list = listOf(1, 2, 3, 4, 5)
    val chunks = list.chunked(2)
    if (chunks != listOf(listOf(1, 2), listOf(3, 4), listOf(5))) return "chunked: $chunks"
    val windows = list.windowed(2)
    if (windows != listOf(listOf(1, 2), listOf(2, 3), listOf(3, 4), listOf(4, 5))) return "windowed: $windows"
    val sums = list.windowed(3, step = 2, partialWindows = true) { it.sum() }
    if (sums != listOf(6, 12, 5)) return "sums: $sums"
    return "OK"
}
