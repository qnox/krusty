// A library class without a primary constructor declares a vararg secondary constructor that
// delegates to another constructor of the class. A program constructs it through that vararg
// constructor.
// MODULE: lib
package config

interface Source {
    fun read(key: String): String
}

open class MapSource : Source {
    private val entries: MutableMap<String, String>

    internal constructor(entries: MutableMap<String, String>) : super() {
        this.entries = entries
    }

    constructor(vararg values: Pair<String, String>) : this(values.toMap().toMutableMap())

    override fun read(key: String): String =
        entries[key] ?: throw IllegalStateException("missing " + key)
}

// MODULE: main(lib)
import config.*

fun box(): String {
    val source: Source = MapSource("a" to "1", "b" to "2")
    val read = source.read("a") + source.read("b")
    return if (read == "12") "OK" else "FAIL $read"
}
