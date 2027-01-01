// MODULE: lib
// FILE: lib.kt
class Builder {
    val log = StringBuilder()

    fun put(text: String) {
        log.append(text)
    }
}

class Sink {
    fun emit(fill: (Builder.() -> Unit)?): String {
        val builder = Builder()
        fill?.invoke(builder)
        return builder.log.toString()
    }
}

// MODULE: box(lib)
// FILE: box.kt
fun maybe(value: String): String? = value

fun absent(): String? = null

// The parameter of a member declared in a dependency gives each branch of a conditional argument
// its receiver, as the parameter of a member declared in this module does.
fun box(): String {
    val text: String? = maybe("text")
    val none: String? = absent()
    if (Sink().emit(if (text == null) null else ({ put(text) })) != "text") return "Fail else"
    if (Sink().emit(if (text != null) ({ put(text) }) else null) != "text") return "Fail then"
    if (Sink().emit(if (none == null) null else ({ put(none) })) != "") return "Fail null"
    return "OK"
}
