// MODULE: lib
// FILE: lib.kt
package lib

interface Settings {
    var level: String
    var count: Int
    val name: String
}

abstract class Holder<T>(open var held: T) {
    abstract var spare: T
}

object Configuration {
    val log = StringBuilder()

    val direct: Settings = object : Settings {
        private var stored = "a"
        override var level: String
            get() = stored
            set(value) {
                stored = value
                log.append(value)
            }
        override var count: Int = 1
        override var name: String = "direct"
    }

    fun holder(first: String): Holder<String> = object : Holder<String>(first) {
        override var held: String = "$first!"
        override var spare: String = first
            set(value) {
                field = "<$value>"
            }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    val settings = Configuration.direct
    settings.level = "b"
    settings.level += "c"
    settings.count++
    if (settings.level != "bc") return "level: ${settings.level}"
    if (settings.count != 2) return "count: ${settings.count}"
    if (settings.name != "direct") return "name: ${settings.name}"
    if (Configuration.log.toString() != "bbc") return "log: ${Configuration.log}"

    val holder = Configuration.holder("x")
    if (holder.held != "x!") return "held: ${holder.held}"
    holder.held = "y"
    holder.spare = "z"
    if (holder.held != "y") return "held: ${holder.held}"
    if (holder.spare != "<z>") return "spare: ${holder.spare}"
    return "OK"
}
