// A lambda literal converted through a wrapper class inside an inline function another file
// declares: the call site constructs the declaring file's wrapper from a local holding the literal.
// FILE: inline.kt
fun interface Plain<T> { fun accept(t: T) }

class Holder<T>(private val value: T) {
    fun check(consumer: Plain<in T>) { consumer.accept(value) }
}

inline fun viaInline(holder: Holder<String>, crossinline sink: (String) -> Unit) {
    holder.check { sink(it) }
}

// FILE: main.kt
fun box(): String {
    var seen = ""
    viaInline(Holder("O")) { seen += it }
    viaInline(Holder("K")) { seen += it }
    return seen
}
