interface CharProducer {
    fun toChar(): Char
}

class CustomNumber(val value: Int) : Number(), CharProducer {
    override fun toInt(): Int = value
    override fun toByte(): Byte = toInt().toByte()
    override fun toDouble(): Double = toInt().toDouble()
    override fun toFloat(): Float = toInt().toFloat()
    override fun toLong(): Long = toInt().toLong()
    override fun toShort(): Short = toInt().toShort()
}

fun readDouble(number: Number): Double = number.toDouble()

fun readInt(number: Number): Int = number.toInt()

fun readLong(number: Number): Long = number.toLong()

fun box(): String {
    val mine = CustomNumber('*'.code)
    val direct = mine.toInt().toChar()
    if (direct != '*') return "Fail direct: $direct"
    val erased: Any = mine
    if (erased !is Number) return "Fail is Number"
    if (readDouble(mine) != 42.0) return "Fail mine double"
    if (readInt(mine) != 42) return "Fail mine int"
    if (readLong(mine) != 42L) return "Fail mine long"
    if (readDouble(7) != 7.0) return "Fail boxed double"
    if (readInt(7L) != 7) return "Fail boxed int"
    if (readLong(7.9) != 7L) return "Fail boxed long"
    return "OK"
}
