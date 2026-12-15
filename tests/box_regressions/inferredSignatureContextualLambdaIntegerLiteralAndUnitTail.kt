// WITH_STDLIB

fun makeBytes() = ByteArray(4) { 1 }

fun makeNegBytes() = ByteArray(2) { -1 }

fun makeJoinBytes(flag: Boolean) = ByteArray(2) { if (flag) 1 else 2 }

fun makeShorts() = ShortArray(2) { 1000 }

fun makeLongs() = LongArray(2) { 1 }

fun makeUBytes() = UByteArray(2) { 1u }

fun makeNullableByte(f: (Int) -> Byte?): Byte? = f(0)

fun inferredNullableByte(flag: Boolean) = makeNullableByte { if (flag) 1 else null }

class Holder(val list: List<(Int) -> Unit>)

fun wrapUnit(block: () -> Unit): String {
    block()
    return "OK"
}

fun inferredUnitLambda() = wrapUnit {
    val h = Holder(listOf({ _ -> }))
    h.list.size
}

fun box(): String {
    val bytes = makeBytes()
    if (bytes.size != 4 || bytes[0] != 1.toByte() || bytes[3] != 1.toByte()) return "fail bytes"
    val neg = makeNegBytes()
    if (neg.size != 2 || neg[0] != (-1).toByte()) return "fail neg"
    val joinT = makeJoinBytes(true)
    val joinF = makeJoinBytes(false)
    if (joinT[0] != 1.toByte() || joinF[0] != 2.toByte()) return "fail join"
    val shorts = makeShorts()
    if (shorts.size != 2 || shorts[0] != 1000.toShort()) return "fail shorts"
    val longs = makeLongs()
    if (longs.size != 2 || longs[0] != 1L) return "fail longs"
    val ubytes = makeUBytes()
    if (ubytes.size != 2 || ubytes[0] != 1.toUByte()) return "fail ubytes"
    if (inferredNullableByte(true) != 1.toByte() || inferredNullableByte(false) != null) {
        return "fail nullable"
    }
    return inferredUnitLambda()
}
