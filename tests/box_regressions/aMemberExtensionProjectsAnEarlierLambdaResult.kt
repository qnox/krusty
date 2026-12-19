open class Base<T>(val value: T)
class Derived<T>(value: T) : Base<T>(value)

class Out {
    var text = ""
    fun add(part: String) { text += part }
}

fun <T> build(block: Out.() -> T): String {
    val out = Out()
    out.block()
    return out.text
}

class Pick {
    fun <R> Out.project(selector: () -> Base<R>, printer: (R) -> String) {
        add(printer(selector().value))
    }

    fun run(): String = build {
        project(selector = { Derived("OK") }, printer = { value -> value })
    }
}

fun box(): String = Pick().run()
