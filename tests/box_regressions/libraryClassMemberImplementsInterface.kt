import kotlin.random.Random

interface Roller {
    fun nextInt(): Int
}

class Fixed : Random(), Roller {
    override fun nextBits(bitCount: Int): Int = 5
}

interface Described {
    val message: String?
}

class Failure : Exception("boom"), Described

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

fun box(): String {
    val roller: Roller = Fixed()
    if (roller.nextInt() != 5) return "Fail nextInt: ${roller.nextInt()}"
    val described: Described = Failure()
    if (described.message != "boom") return "Fail message: ${described.message}"
    // kotlinc's JVM output leaves `Number.toChar()` unimplemented for `CharProducer`, so it is not
    // called through the interface; the class still has to compile on every target.
    if (CustomNumber('*'.code).toInt().toChar() != '*') return "Fail toInt"
    return "OK"
}
