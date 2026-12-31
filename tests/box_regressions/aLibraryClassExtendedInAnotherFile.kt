// A class of another file extends a library class whose layout only the program's own classes ask
// for, and a call reaches its members through that layout.

// FILE: parents.kt
class Half(private val doubled: Int) : Number() {
    override fun toDouble(): Double = doubled / 2.0
    override fun toFloat(): Float = doubled / 2.0f
    override fun toLong(): Long = doubled / 2L
    override fun toInt(): Int = doubled / 2
    override fun toShort(): Short = (doubled / 2).toShort()
    override fun toByte(): Byte = (doubled / 2).toByte()
}
// FILE: main.kt
fun box(): String {
    val half = Half(9)
    return if (half.toInt() == 4) "OK" else "f"
}
