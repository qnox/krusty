operator fun Int?.inc(): Int? = null

fun declaredOnly(): String {
    var n: Int? = 1
    val m = n++
    return "$m/$n"
}

fun provenByAssignment(): String {
    var n: Int?
    n = 1
    val m = n++
    return "$m/$n"
}

fun provenByNullCheck(p: Int?): String {
    var n: Int? = p
    if (n == null) return "none"
    val m = n++
    return "$m/$n"
}

fun prefixProven(): String {
    var n: Int?
    n = 1
    val m = ++n
    return "$m/$n"
}

fun statementProven(): String {
    var n: Int?
    n = 1
    n++
    return "$n"
}

fun box(): String {
    if (declaredOnly() != "1/null") return "fail declaredOnly ${declaredOnly()}"
    if (provenByAssignment() != "1/2") return "fail provenByAssignment ${provenByAssignment()}"
    if (provenByNullCheck(5) != "5/6") return "fail provenByNullCheck ${provenByNullCheck(5)}"
    if (prefixProven() != "2/2") return "fail prefixProven ${prefixProven()}"
    if (statementProven() != "2") return "fail statementProven ${statementProven()}"
    return "OK"
}
