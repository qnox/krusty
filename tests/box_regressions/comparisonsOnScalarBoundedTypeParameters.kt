// WITH_STDLIB
// Comparisons and equality on values of type parameters bounded by a builtin scalar compare as
// that scalar, with the operand on either side and mixed operand types.
fun <T : Int> cmpIntLongL(x: T, y: Long): Boolean = x < y
fun <T : Long> cmpIntLongR(x: Int, y: T): Boolean = x < y
fun <T : Int, U : Long> cmpIntLongB(x: T, y: U): Boolean = x < y
fun <T : Int, U : Long> ctIntLong(x: T, y: U): Int = x.compareTo(y)
fun <T : Long> cmpLongIntL(x: T, y: Int): Boolean = x < y
fun <T : Int> cmpLongIntR(x: Long, y: T): Boolean = x < y
fun <T : Long, U : Int> cmpLongIntB(x: T, y: U): Boolean = x < y
fun <T : Long, U : Int> ctLongInt(x: T, y: U): Int = x.compareTo(y)
fun <T : Int> cmpIntIntL(x: T, y: Int): Boolean = x < y
fun <T : Int> cmpIntIntR(x: Int, y: T): Boolean = x < y
fun <T : Int, U : Int> cmpIntIntB(x: T, y: U): Boolean = x < y
fun <T : Int, U : Int> ctIntInt(x: T, y: U): Int = x.compareTo(y)
fun <T : Long> cmpLongLongL(x: T, y: Long): Boolean = x < y
fun <T : Long> cmpLongLongR(x: Long, y: T): Boolean = x < y
fun <T : Long, U : Long> cmpLongLongB(x: T, y: U): Boolean = x < y
fun <T : Long, U : Long> ctLongLong(x: T, y: U): Int = x.compareTo(y)
fun <T : Float> cmpFloatDoubleL(x: T, y: Double): Boolean = x < y
fun <T : Double> cmpFloatDoubleR(x: Float, y: T): Boolean = x < y
fun <T : Float, U : Double> cmpFloatDoubleB(x: T, y: U): Boolean = x < y
fun <T : Float, U : Double> ctFloatDouble(x: T, y: U): Int = x.compareTo(y)
fun <T : Double> cmpDoubleIntL(x: T, y: Int): Boolean = x < y
fun <T : Int> cmpDoubleIntR(x: Double, y: T): Boolean = x < y
fun <T : Double, U : Int> cmpDoubleIntB(x: T, y: U): Boolean = x < y
fun <T : Double, U : Int> ctDoubleInt(x: T, y: U): Int = x.compareTo(y)
fun <T : Byte> cmpByteShortL(x: T, y: Short): Boolean = x < y
fun <T : Short> cmpByteShortR(x: Byte, y: T): Boolean = x < y
fun <T : Byte, U : Short> cmpByteShortB(x: T, y: U): Boolean = x < y
fun <T : Byte, U : Short> ctByteShort(x: T, y: U): Int = x.compareTo(y)
fun <T : Short> cmpShortLongL(x: T, y: Long): Boolean = x < y
fun <T : Long> cmpShortLongR(x: Short, y: T): Boolean = x < y
fun <T : Short, U : Long> cmpShortLongB(x: T, y: U): Boolean = x < y
fun <T : Short, U : Long> ctShortLong(x: T, y: U): Int = x.compareTo(y)
fun <T : Byte> eqByte(x: T, y: Byte): Boolean = x == y
fun <T : Short> eqShort(x: T, y: Short): Boolean = x == y
fun <T : Int> eqInt(x: T, y: Int): Boolean = x == y
fun <T : Long> eqLong(x: T, y: Long): Boolean = x == y
fun <T : Float> eqFloat(x: T, y: Float): Boolean = x == y
fun <T : Double> eqDouble(x: T, y: Double): Boolean = x == y
fun <T : UByte> ueqUByte(x: T, y: UByte): Boolean = x == y
fun <T : UShort> ueqUShort(x: T, y: UShort): Boolean = x == y
fun <T : UInt> ucmpUInt(x: T, y: UInt): Boolean = x < y
fun <T : UInt> uctUInt(x: UInt, y: T): Int = x.compareTo(y)
fun <T : UInt> ueqUInt(x: T, y: UInt): Boolean = x == y
fun <T : ULong> ucmpULong(x: T, y: ULong): Boolean = x < y
fun <T : ULong> uctULong(x: ULong, y: T): Int = x.compareTo(y)
fun <T : ULong> ueqULong(x: T, y: ULong): Boolean = x == y

fun box(): String {
    if ("" + cmpIntLongL(100000, 3000000000L) != "true") return "fail cmpIntLongL"
    if ("" + cmpIntLongR(100000, 3000000000L) != "true") return "fail cmpIntLongR"
    if ("" + cmpIntLongB(100000, 3000000000L) != "true") return "fail cmpIntLongB"
    if ("" + ctIntLong(100000, 3000000000L) != "-1") return "fail ctIntLong"
    if ("" + cmpLongIntL(5000000000L, 30000) != "false") return "fail cmpLongIntL"
    if ("" + cmpLongIntR(5000000000L, 30000) != "false") return "fail cmpLongIntR"
    if ("" + cmpLongIntB(5000000000L, 30000) != "false") return "fail cmpLongIntB"
    if ("" + ctLongInt(5000000000L, 30000) != "1") return "fail ctLongInt"
    if ("" + cmpIntIntL(100000, 30000) != "false") return "fail cmpIntIntL"
    if ("" + cmpIntIntR(100000, 30000) != "false") return "fail cmpIntIntR"
    if ("" + cmpIntIntB(100000, 30000) != "false") return "fail cmpIntIntB"
    if ("" + ctIntInt(100000, 30000) != "1") return "fail ctIntInt"
    if ("" + cmpLongLongL(5000000000L, 3000000000L) != "false") return "fail cmpLongLongL"
    if ("" + cmpLongLongR(5000000000L, 3000000000L) != "false") return "fail cmpLongLongR"
    if ("" + cmpLongLongB(5000000000L, 3000000000L) != "false") return "fail cmpLongLongB"
    if ("" + ctLongLong(5000000000L, 3000000000L) != "1") return "fail ctLongLong"
    if ("" + cmpFloatDoubleL(1.5f, 1.25) != "false") return "fail cmpFloatDoubleL"
    if ("" + cmpFloatDoubleR(1.5f, 1.25) != "false") return "fail cmpFloatDoubleR"
    if ("" + cmpFloatDoubleB(1.5f, 1.25) != "false") return "fail cmpFloatDoubleB"
    if ("" + ctFloatDouble(1.5f, 1.25) != "1") return "fail ctFloatDouble"
    if ("" + cmpDoubleIntL(2.25, 30000) != "true") return "fail cmpDoubleIntL"
    if ("" + cmpDoubleIntR(2.25, 30000) != "true") return "fail cmpDoubleIntR"
    if ("" + cmpDoubleIntB(2.25, 30000) != "true") return "fail cmpDoubleIntB"
    if ("" + ctDoubleInt(2.25, 30000) != "-1") return "fail ctDoubleInt"
    if ("" + cmpByteShortL(7.toByte(), 7.toShort()) != "false") return "fail cmpByteShortL"
    if ("" + cmpByteShortR(7.toByte(), 7.toShort()) != "false") return "fail cmpByteShortR"
    if ("" + cmpByteShortB(7.toByte(), 7.toShort()) != "false") return "fail cmpByteShortB"
    if ("" + ctByteShort(7.toByte(), 7.toShort()) != "0") return "fail ctByteShort"
    if ("" + cmpShortLongL(300.toShort(), 3000000000L) != "true") return "fail cmpShortLongL"
    if ("" + cmpShortLongR(300.toShort(), 3000000000L) != "true") return "fail cmpShortLongR"
    if ("" + cmpShortLongB(300.toShort(), 3000000000L) != "true") return "fail cmpShortLongB"
    if ("" + ctShortLong(300.toShort(), 3000000000L) != "-1") return "fail ctShortLong"
    if ("" + eqByte(7.toByte(), 7.toByte()) != "true") return "fail eqByte"
    if ("" + eqShort(300.toShort(), 300.toShort()) != "true") return "fail eqShort"
    if ("" + eqInt(100000, 100000) != "true") return "fail eqInt"
    if ("" + eqLong(5000000000L, 5000000000L) != "true") return "fail eqLong"
    if ("" + eqFloat(1.5f, 1.5f) != "true") return "fail eqFloat"
    if ("" + eqDouble(2.25, 2.25) != "true") return "fail eqDouble"
    if ("" + ueqUByte(200u.toUByte(), 200u.toUByte()) != "true") return "fail ueqUByte"
    if ("" + ueqUShort(60000u.toUShort(), 60000u.toUShort()) != "true") return "fail ueqUShort"
    if ("" + ucmpUInt(4000000000u, 7u) != "false") return "fail ucmpUInt"
    if ("" + uctUInt(4000000000u, 7u) != "1") return "fail uctUInt"
    if ("" + ueqUInt(4000000000u, 4000000000u) != "true") return "fail ueqUInt"
    if ("" + ucmpULong(10000000000000000000uL, 7uL) != "false") return "fail ucmpULong"
    if ("" + uctULong(10000000000000000000uL, 7uL) != "1") return "fail uctULong"
    if ("" + ueqULong(10000000000000000000uL, 10000000000000000000uL) != "true") return "fail ueqULong"
    return "OK"
}
