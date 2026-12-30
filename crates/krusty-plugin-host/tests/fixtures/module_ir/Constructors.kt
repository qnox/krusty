package constructors

class Endpoint(val host: String, private val port: Int) {
    var label: String = host
}

class Plain(value: Int) {
    val doubled: Int = value * 2
}

class Hidden private constructor(var name: String?, count: Int) {
    val seen: Int = count + 1

    fun shown(): String? = this.name
}

fun label(endpoint: Endpoint): String = endpoint.host + endpoint.label

fun make(): Endpoint = Endpoint("h", 1)

fun scaled(count: Int): Int = Plain(count).doubled
