// A library body calls a member of a class private to its file that extends a class of another
// library: the private class's constructor delegates through a file-private sealed class to the
// dependency's constructor, on every lane (on Native and Wasm the bodies are lowered from the
// libraries' KLIBs).
// MODULE: base
open class Base(val tag: String) {
    open fun describe(): String = tag
}

// MODULE: lib(base)
private sealed class Mid(tag: String) : Base(tag) {
    abstract fun current(): String

    override fun describe(): String = super.describe() + current()
}

private class Leaf : Mid("leaf:") {
    override fun current(): String = "ok"
}

private fun describeMid(mid: Mid): String = mid.describe()

fun leafDescription(): String = describeMid(Leaf())

// MODULE: main(lib, base)
fun box(): String {
    val description = leafDescription()
    return if (description == "leaf:ok") "OK" else description
}
