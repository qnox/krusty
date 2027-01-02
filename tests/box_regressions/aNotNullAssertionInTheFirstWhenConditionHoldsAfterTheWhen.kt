class Url(val port: Int, val name: String)

fun parse(text: String): Url? = if (text.isEmpty()) null else Url(1, text)

fun withoutSubject(text: String): String {
    val url = parse(text)
    val port =
        when {
            url!!.port != 0 -> "p"
            else -> url.name
        }
    return port + url.port
}

fun withSubject(text: String): String {
    val url = parse(text)
    val port =
        when (url!!.port) {
            0 -> url.name
            else -> "p"
        }
    return port + url.port
}

fun firstCandidate(text: String): String {
    val url = parse(text)
    val port =
        when (1) {
            url!!.port -> "p"
            else -> url.name
        }
    return port + url.port
}

fun withoutElse(text: String): String {
    var url = parse(text)
    var port = "p"
    when {
        url!!.port == 0 -> port = url.name
    }
    return port + url.port
}

fun box(): String {
    val result = withoutSubject("a") + withSubject("a") + firstCandidate("a") + withoutElse("a")
    return if (result == "p1p1p1p1") "OK" else result
}
