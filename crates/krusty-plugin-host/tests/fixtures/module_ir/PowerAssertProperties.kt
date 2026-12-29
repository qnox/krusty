package powerassert

fun label(value: Int): String = "n=" + value

val first: String = label(1)

internal var second = 2

fun check(expected: String) {
    require(label(3) == expected)
}

fun box(): String {
    var result = ""
    try {
        check("n=3")
        check("n=4")
    } catch (e: Throwable) {
        result = "${e.message}"
    }
    return result
}
