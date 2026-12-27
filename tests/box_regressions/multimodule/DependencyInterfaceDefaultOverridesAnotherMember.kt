// MODULE: lib
// FILE: Library.kt
package fixtures

interface Source {
    fun find(key: String): Any?
    fun count(): Int
}

interface Entry : Source {
    val name: String

    override fun find(key: String): Any? = if (key == name) this else null

    override fun count(): Int = 1
}

class Handle(override val name: String) : Entry

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    val handle = Handle("job")
    val entry: Entry = handle
    val source: Source = handle
    if (entry.find("job") !== handle) return "fail: through Entry, own key"
    if (source.find("job") !== handle) return "fail: through Source, own key"
    if (entry.find("other") != null) return "fail: through Entry, other key"
    if (source.find("other") != null) return "fail: through Source, other key"
    if (entry.count() != 1) return "fail: Entry count"
    if (source.count() != 1) return "fail: Source count"
    return "OK"
}
