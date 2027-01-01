package powerassert

fun label(value: Int): String = "n=" + value

val first: String = label(1)

internal var second = 2

fun check(expected: String) {
    second = second + 1
    require(first + label(second) == expected)
}

fun box(): String {
    var result = ""
    try {
        check("n=1n=3")
        check("unset")
    } catch (e: Throwable) {
        result = "${e.message}"
    }
    return result
}
