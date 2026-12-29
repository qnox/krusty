fun checked(x: List<String>, s: String): Int {
    val a = x.let {
        require(it.size == 2) { "bad $s" }
        it[0]
    }
    val m = x.map { it.length }
    return a.length + m.size
}

fun nested(x: List<String>): Int {
    val a = x.let { l ->
        l.let { r ->
            require(r.isNotEmpty()) { "empty" }
            r[0]
        }
    }
    val m = x.map { it.length }
    return a.length + m.size
}

fun box(): String {
    if (checked(listOf("ab", "c"), "s") != 4) return "fail checked"
    try {
        checked(listOf("ab"), "s")
        return "fail checked should throw"
    } catch (e: IllegalArgumentException) {
        if (e.message != "bad s") return "fail message ${e.message}"
    }
    if (nested(listOf("abc")) != 4) return "fail nested"
    return "OK"
}
