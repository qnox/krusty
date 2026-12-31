// `super.p` runs the nearest declaration of `p` above the access, which may stand in a class or an
// interface the named class only inherits from.
var written = 0

interface Sized {
    val size: Int get() = 8
    var width: Int
        get() = 1
        set(value) {
            written = value
        }
}

open class ThroughInterface : Sized

interface Between : Sized

class FromClass : ThroughInterface() {
    override val size: Int get() = super.size + 1
    override var width: Int
        get() = super.width + 1
        set(value) {
            super.width = value * 2
        }
}

class FromInterface : Between {
    override val size: Int get() = super.size + 2
}

interface Last<T> {
    val last: T
}

interface IntLast : Last<Int> {
    override val last: Int get() = 80
}

open class ThroughNarrowed : IntLast

class FromNarrowed : ThroughNarrowed() {
    override val last: Int get() = super.last + 1
}

open class Stored {
    open val size: Int = 5
    open var text = "a"
}

open class ThroughClass : Stored()

class FromStored : ThroughClass() {
    override val size: Int get() = super.size + 1
    override var text: String
        get() = super.text + "!"
        set(value) {
            super.text = value + value
        }
}

fun box(): String {
    val fromClass = FromClass()
    fromClass.width = 4
    if (fromClass.size != 9 || fromClass.width != 2 || written != 8) return "class: ${fromClass.size}"
    if (FromInterface().size != 10) return "interface: ${FromInterface().size}"

    val narrowed: Last<Int> = FromNarrowed()
    if (narrowed.last != 81) return "narrowed: ${narrowed.last}"

    val stored: Stored = FromStored()
    stored.text = "x"
    if (stored.size != 6 || stored.text != "xx!") return "stored: ${stored.size} ${stored.text}"
    return "OK"
}
