// A class names the interface in `super<I>.i()` where another file of the module declares `I`,
// for functions and properties.
// WITH_STDLIB

// FILE: api.kt
interface Named {
    val kind: String get() = "named"
    fun describe(): String = "name"
    fun tag(prefix: String): String = prefix + "!"
}

interface Counted {
    var last: String
        get() = "none"
        set(value) {
            log += "counted $value;"
        }
    val badge: String get() = "badge"
    fun inherited(): String = "inherited"
}

interface Recounted : Counted

var log = ""

interface Sized {
    val kind: String get() = "sized"
    fun describe(): String = "size"
}

// FILE: main.kt
class Both : Named, Sized, Recounted {
    override var last: String
        get() = super<Recounted>.last + "."
        set(value) {
            super<Recounted>.last = value
        }
    override val badge: String get() = super<Recounted>.badge + "+"
    override fun inherited(): String = super<Recounted>.inherited() + "!"
    override val kind: String get() = super<Named>.kind + " " + super<Sized>.kind
    override fun describe(): String = super<Named>.describe() + " " + super<Sized>.describe()
    override fun tag(prefix: String): String = super<Named>.tag(prefix) + "?"
}

fun box(): String {
    val both = Both()
    if (both.kind != "named sized") return "fail kind: ${both.kind}"
    if (both.describe() != "name size") return "fail describe: ${both.describe()}"
    val tagged = both.tag("t")
    if (tagged != "t!?") return "fail tag: $tagged"
    if (both.last != "none.") return "fail last: ${both.last}"
    both.last = "x"
    if (log != "counted x;") return "fail set: $log"
    if (both.badge != "badge+") return "fail badge: ${both.badge}"
    if (both.inherited() != "inherited!") return "fail inherited: ${both.inherited()}"
    return "OK"
}
