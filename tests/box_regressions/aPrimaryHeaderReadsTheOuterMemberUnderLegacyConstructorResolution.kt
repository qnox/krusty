// LANGUAGE: -ImprovedResolutionInSecondaryConstructors

abstract class Base(val name: String) {
    fun get(): String = name
}

class Host {
    private val name = "outer"

    private fun label(): String = "label"

    inner class Read : Base("$name read")

    inner class Call : Base(label()) {
        fun label(): String = "inner"
    }

    inner class Default(val value: String = name) {
        val name: String = "inner"
    }

    val anonymous: String = object : Base(name) {}.get()

    fun all(): String =
        Read().get() + " " + Call().get() + " " + Default().value + " " + anonymous
}

fun box(): String {
    val result = Host().all()
    return if (result == "outer read label outer outer") "OK" else result
}
