// MODULE: lib
// A library function declares a local class that overrides an open method of a library class and
// calls both that method and a final one through `super`. Neither method overrides a dependency
// member, so each call has no member to name and stays the direct call of the method.
open class Composer : Comparable<Composer> {
    override fun compareTo(other: Composer): Int = 0

    fun quote(value: String): String = "\"" + value + "\""

    open fun printQuoted(value: String): String = quote(value)
}

fun quoteLocally(value: String): String {
    open class Local : Composer() {
        override fun printQuoted(value: String): String = super.printQuoted(value) + super.quote(value) + "#"
    }
    return Local().printQuoted(value)
}

// MODULE: main(lib)
fun box(): String {
    val quoted = "\"a\""
    val local = quoteLocally("a")
    return if (local == quoted + quoted + "#") "OK" else "local: $local"
}
