class BooleanDefault<T : Boolean>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class ByteDefault<T : Byte>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class ShortDefault<T : Short>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class IntDefault<T : Int>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class LongDefault<T : Long>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class FloatDefault<T : Float>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
class DoubleDefault<T : Double>(private val fallback: T) {
fun value(x: T = fallback): T = x
}
fun box(): String {
if (!BooleanDefault(true).value()) return "Boolean"
if (ByteDefault(1.toByte()).value() != 1.toByte()) return "Byte"
if (ShortDefault(2.toShort()).value() != 2.toShort()) return "Short"
if (IntDefault(3).value() != 3) return "Int"
if (LongDefault(4L).value() != 4L) return "Long"
if (FloatDefault(5.0f).value() != 5.0f) return "Float"
if (DoubleDefault(6.0).value() != 6.0) return "Double"
return "OK"
}
