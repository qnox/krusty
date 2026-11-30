fun change(spread: Array<String>): String {
    spread[0] = "after"
    return "tail"
}

fun box(): String {
    val spread = arrayOf("before")
    return arrayOf(*spread, change(spread)).joinToString()
}
