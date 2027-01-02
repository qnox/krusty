// A library body calls members of interfaces private to the library through classes that override
// them with a covariant reference result and with a specialized primitive result, on every lane
// (on Native and Wasm the bodies are lowered from the library's KLIB).
// MODULE: lib
private interface Element {
    fun describe(): String
}

private class Obj : Element {
    override fun describe(): String = "obj"
}

private interface Holder {
    val value: Element
}

private class Wrapper(override val value: Obj) : Holder

private interface Source<T> {
    fun next(): T
}

private class Counter : Source<Int> {
    override fun next(): Int = 7
}

fun readWrapped(): String {
    val holder: Holder = Wrapper(Obj())
    return holder.value.describe()
}

fun readCounter(): Int {
    val source: Source<Int> = Counter()
    return source.next()
}

// MODULE: main(lib)
fun box(): String {
    val wrapped = readWrapped()
    if (wrapped != "obj") return wrapped
    val counted = readCounter()
    return if (counted == 7) "OK" else counted.toString()
}
