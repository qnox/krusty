inline fun pick(flag: Boolean, limit: Int = 3): Int {
    when {
        flag -> return limit
    }
    return -limit
}

fun box(): String {
    if (pick(true) != 3) return "fail1"
    if (pick(false) != -3) return "fail2"
    return "OK"
}
