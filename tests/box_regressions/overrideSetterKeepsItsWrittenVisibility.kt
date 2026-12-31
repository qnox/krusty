// An `override var` over a `val` keeps the visibility its own setter is written with: the property
// inherits the overridden member's visibility, the setter does not. A bodiless `private set` has no
// setter method at all, a written one is private, and a `protected set` stays callable from a
// subclass.
interface HasLength {
    val length: Int
}

open class OpenBase {
    open val size: Int = 0
}

class Collected : HasLength {
    private val chars = CharArray(4)

    override var length: Int = 0
        private set

    fun add(c: Char) {
        chars[length++] = c
    }
}

class Sized : OpenBase() {
    override var size: Int = 0
        private set

    fun bump() {
        size += 2
    }
}

class Doubled : HasLength {
    override var length: Int = 0
        private set(value) {
            field = value * 2
        }

    fun set(value: Int) {
        length = value
    }
}

open class Guarded : HasLength {
    override var length: Int = 0
        protected set
}

class Writer : Guarded() {
    fun write(value: Int) {
        length = value
    }
}

fun box(): String {
    val collected = Collected()
    collected.add('a')
    collected.add('b')
    if (collected.length != 2) return "collected: ${collected.length}"
    val sized = Sized()
    sized.bump()
    sized.bump()
    if (sized.size != 4) return "sized: ${sized.size}"
    val doubled = Doubled()
    doubled.set(21)
    if (doubled.length != 42) return "doubled: ${doubled.length}"
    val writer = Writer()
    writer.write(5)
    if (writer.length != 5) return "guarded: ${writer.length}"
    return "OK"
}
