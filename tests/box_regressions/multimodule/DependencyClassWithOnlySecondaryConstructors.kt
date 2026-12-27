// A library class declares secondary constructors only; one delegates to another of the class
// instead of the superclass. A program constructs it through the delegating one and calls its
// members, which the unit materializes with the class.
// MODULE: lib
package config

interface Source {
    fun read(key: String): String
}

open class MapSource : Source {
    private val entries: MutableMap<String, String>
    private val prefix: String

    internal constructor(entries: MutableMap<String, String>, prefix: String) : super() {
        this.entries = entries
        this.prefix = prefix
    }

    constructor() : this(mutableMapOf(), "")

    fun put(key: String, value: String) {
        entries[prefix + key] = value
    }

    override fun read(key: String): String =
        entries[prefix + key] ?: throw IllegalStateException("missing " + key)
}

// MODULE: main(lib)
import config.*

fun box(): String {
    val source = MapSource()
    source.put("a", "1")
    val reader: Source = source
    val read = reader.read("a")
    return if (read == "1") "OK" else "FAIL $read"
}
