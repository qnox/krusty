// An entry body that declares nothing leaves the entry an instance of the enum class itself; one
// with an initializer or a nested class makes a class for it.

enum class Braced {
    EMPTY { },
    SEMICOLON { ; },
    COMMENTED { /* nothing */ },
    INITIALIZED {
        init {
        }
    },
    NESTING {
        inner class Inner
    };
}

fun box(): String {
    var names = ""
    for (entry in Braced.values()) names += entry.name + ";"
    if (names != "EMPTY;SEMICOLON;COMMENTED;INITIALIZED;NESTING;") return "Fail 1: $names"
    if (Braced.EMPTY == Braced.SEMICOLON) return "Fail 2"
    return "OK"
}
