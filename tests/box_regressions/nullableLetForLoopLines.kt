val sb = StringBuilder()

fun testInt(right: Int?) {
    right?.let {
        for (i in 0..it) { sb.append(i) }
    }
    sb.appendLine()
}

fun box(): String {
    testInt(2)
    return if (sb.toString() == "012\n") "OK" else sb.toString()
}
