// WITH_STDLIB

fun box(): String {
    val array: Array<out String> = arrayOf("a", "b", "c")
    val joined = array.reduce { accumulator, element -> accumulator + element }
    return if (joined == "abc") "OK" else "Fail: $joined"
}
