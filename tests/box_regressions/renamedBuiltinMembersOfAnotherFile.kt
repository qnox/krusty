// Members of a builtin interface or class that the JVM names differently, called on a class of
// another file that writes them itself, inherits them, or delegates them.

// FILE: parents.kt
open class Repeated(private val letter: Char, override val length: Int) : CharSequence {
    override fun get(index: Int): Char = letter + index
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        Repeated(letter + startIndex, endIndex - startIndex)
}

open class Text(text: CharSequence) : CharSequence by text

class Half(private val doubled: Int) : Number() {
    override fun toDouble(): Double = doubled / 2.0
    override fun toFloat(): Float = doubled / 2.0f
    override fun toLong(): Long = doubled / 2L
    override fun toInt(): Int = doubled / 2
    override fun toShort(): Short = (doubled / 2).toShort()
    override fun toByte(): Byte = (doubled / 2).toByte()
}

// FILE: main.kt
class Inheriting : Repeated('p', 3)

class Shouting(text: CharSequence) : Text(text) {
    override fun get(index: Int): Char = super.get(index).uppercaseChar()
}

fun box(): String {
    val letters = Repeated('a', 5)
    if ("${letters[2]}${letters.subSequence(1, 3)[0]}" != "cb") return "written"
    if (Inheriting()[1] != 'q') return "inherited"
    if (Text("abc")[1] != 'b') return "delegated"
    if (Shouting("abc")[1] != 'B') return "overridden"
    val half = Half(9)
    val converted = "${half.toDouble()} ${half.toFloat() + 1} ${half.toLong()} ${half.toInt()} " +
        "${half.toShort()} ${half.toByte()}"
    if (converted != "4.5 5.5 4 4 4 4") return "converted: $converted"
    return "OK"
}
