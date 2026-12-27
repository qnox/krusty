package powerassert

class Endpoint(val host: String, private val port: Int) {
    var label: String = host

    fun shown(): String = label + port
}

class Scaled(factor: Int) {
    val doubled: Int = factor * 2
}

val endpoint: String = "h"

fun check(expected: String) {
    require(endpoint + "!" == expected)
}

fun box(): String {
    var result = ""
    try {
        check("h!")
        check("unset")
    } catch (e: Throwable) {
        result = "${e.message}"
    }
    return result
}
