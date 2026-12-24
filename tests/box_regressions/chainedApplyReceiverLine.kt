// WITH_STDLIB
fun box(): String {
    val builder = StringBuilder()
        .append("O")
        .apply { append("K") }
    return builder.toString()
}
