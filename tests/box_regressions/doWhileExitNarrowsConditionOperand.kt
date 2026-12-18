fun next(i: Int): String? = if (i > 2) "x" + i else null

fun spin(): String {
    var permit: String?
    var iter = 0
    do {
        permit = next(iter++)
    } while (permit == null)
    return permit
}

fun brokenOut(): String {
    var found: String? = null
    var i = 0
    do {
        if (i == 5) break
        found = next(i++)
    } while (found == null)
    return found ?: "broke"
}

fun box(): String {
    if (spin() != "x3") return "spin"
    if (brokenOut() != "x3") return "brokenOut"
    return "OK"
}
