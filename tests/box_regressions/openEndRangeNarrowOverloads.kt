val MinB = Byte.MIN_VALUE
val MinS = Short.MIN_VALUE

fun bbOpen(a: Byte, b: Byte) = a..<b
fun ssOpen(a: Short, b: Short) = a..<b
fun bsOpen(a: Byte, b: Short) = a..<b
fun sbOpen(a: Short, b: Byte) = a..<b
fun biOpen(a: Byte, b: Int) = a..<b
fun ibOpen(a: Int, b: Byte) = a..<b
fun siOpen(a: Short, b: Int) = a..<b
fun isOpen(a: Int, b: Short) = a..<b
fun blOpen(a: Byte, b: Long) = a..<b
fun lbOpen(a: Long, b: Byte) = a..<b
fun slOpen(a: Short, b: Long) = a..<b
fun lsOpen(a: Long, b: Short) = a..<b
fun ilOpen(a: Int, b: Long) = a..<b
fun liOpen(a: Long, b: Int) = a..<b
fun ccOpen(a: Char, b: Char) = a..<b
fun <T : Byte> boundedByteOpen(a: T, b: T) = a..<b
fun <T : Long> boundedLongOpen(a: T, b: T) = a..<b
fun <T : Char> boundedCharOpen(a: T, b: T) = a..<b

fun box(): String {
    val bb = bbOpen(1.toByte(), 5.toByte())
    if (bb.first != 1 || bb.last != 4) return "fail bb=${bb.first}..${bb.last}"
    val ss = ssOpen(2.toShort(), 6.toShort())
    if (ss.first != 2 || ss.last != 5) return "fail ss=${ss.first}..${ss.last}"
    val bs = bsOpen(1.toByte(), 4.toShort())
    if (bs.first != 1 || bs.last != 3) return "fail bs=${bs.first}..${bs.last}"
    val sb = sbOpen(2.toShort(), 5.toByte())
    if (sb.first != 2 || sb.last != 4) return "fail sb=${sb.first}..${sb.last}"
    val bi = biOpen(1.toByte(), 5)
    if (bi.first != 1 || bi.last != 4) return "fail bi=${bi.first}..${bi.last}"
    val ib = ibOpen(1, 5.toByte())
    if (ib.first != 1 || ib.last != 4) return "fail ib=${ib.first}..${ib.last}"
    val si = siOpen(2.toShort(), 6)
    if (si.first != 2 || si.last != 5) return "fail si=${si.first}..${si.last}"
    val isR = isOpen(2, 6.toShort())
    if (isR.first != 2 || isR.last != 5) return "fail isR=${isR.first}..${isR.last}"
    val bl = blOpen(1.toByte(), 5L)
    if (bl.first != 1L || bl.last != 4L) return "fail bl=${bl.first}..${bl.last}"
    val lb = lbOpen(1L, 5.toByte())
    if (lb.first != 1L || lb.last != 4L) return "fail lb=${lb.first}..${lb.last}"
    val sl = slOpen(2.toShort(), 6L)
    if (sl.first != 2L || sl.last != 5L) return "fail sl=${sl.first}..${sl.last}"
    val ls = lsOpen(2L, 6.toShort())
    if (ls.first != 2L || ls.last != 5L) return "fail ls=${ls.first}..${ls.last}"
    val il = ilOpen(1, 5L)
    if (il.first != 1L || il.last != 4L) return "fail il=${il.first}..${il.last}"
    val li = liOpen(1L, 5)
    if (li.first != 1L || li.last != 4L) return "fail li=${li.first}..${li.last}"
    val cc = ccOpen('a', 'd')
    if (cc.first != 'a' || cc.last != 'c') return "fail cc=${cc.first}..${cc.last}"
    val bByte = boundedByteOpen(1.toByte(), 5.toByte())
    if (bByte.first != 1 || bByte.last != 4) return "fail bByte=${bByte.first}..${bByte.last}"
    val bLong = boundedLongOpen(1L, 5L)
    if (bLong.first != 1L || bLong.last != 4L) return "fail bLong=${bLong.first}..${bLong.last}"
    val bChar = boundedCharOpen('a', 'd')
    if (bChar.first != 'a' || bChar.last != 'c') return "fail bChar=${bChar.first}..${bChar.last}"

    var byteStepCount = 0
    for (i in 0.toByte()..<MinB step 3) {
        byteStepCount++
        if (byteStepCount > 23) break
    }
    if (byteStepCount != 0) return "fail byteStepCount=$byteStepCount"

    var shortStepCount = 0
    for (i in 0.toShort()..<MinS step 3) {
        shortStepCount++
        if (shortStepCount > 23) break
    }
    if (shortStepCount != 0) return "fail shortStepCount=$shortStepCount"

    return "OK"
}
