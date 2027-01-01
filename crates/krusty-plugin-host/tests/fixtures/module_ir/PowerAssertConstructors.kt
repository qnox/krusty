package powerassert

class Endpoint(val host: String, private val port: Int) {
    var label: String = host

    fun shown(): String = label + port
}

class Scaled(factor: Int) {
    val doubled: Int = factor * 2
}

val endpoint: String = "h"

// An object in the asserted expression would put its hash code in the message.
fun shown(): String = Endpoint(endpoint, Scaled(4).doubled).shown()

fun check(expected: String) {
    require(shown() == expected)
}

fun box(): String {
    var result = ""
    try {
        check("h8")
        check("unset")
    } catch (e: Throwable) {
        result = "${e.message}"
    }
    return result
}
