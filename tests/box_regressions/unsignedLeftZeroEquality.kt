fun leftUInt(n: UInt): Boolean = 0u == n
fun rightUInt(n: UInt): Boolean = n == 0u
fun leftUIntNe(n: UInt): Boolean = 0u != n
fun rightUIntNe(n: UInt): Boolean = n != 0u

fun leftUIntBang(n: UInt?): Boolean = 0u == n!!
fun rightUIntBang(n: UInt?): Boolean = n!! == 0u
fun leftUByteBang(b: UByte?): Boolean = 0u.toUByte() == b!!
fun rightUByteBang(b: UByte?): Boolean = b!! == 0u.toUByte()
fun leftUShortBang(s: UShort?): Boolean = 0u.toUShort() == s!!
fun rightUShortBang(s: UShort?): Boolean = s!! == 0u.toUShort()

fun leftSigned(i: Int): Boolean = 0 == i
fun rightSigned(i: Int): Boolean = i == 0
fun leftSignedBang(i: Int?): Boolean = 0 == i!!
fun rightSignedBang(i: Int?): Boolean = i!! == 0

fun box(): String {
    if (!leftUInt(0u) || leftUInt(1u)) return "fail leftUInt"
    if (!rightUInt(0u) || rightUInt(1u)) return "fail rightUInt"
    if (leftUIntNe(0u) || !leftUIntNe(1u)) return "fail leftUIntNe"
    if (rightUIntNe(0u) || !rightUIntNe(1u)) return "fail rightUIntNe"
    if (!leftUIntBang(0u) || leftUIntBang(2u)) return "fail leftUIntBang"
    if (!rightUIntBang(0u) || rightUIntBang(2u)) return "fail rightUIntBang"
    if (!leftUByteBang(0u.toUByte()) || leftUByteBang(2u.toUByte())) return "fail leftUByteBang"
    if (!rightUByteBang(0u.toUByte()) || rightUByteBang(2u.toUByte())) return "fail rightUByteBang"
    if (!leftUShortBang(0u.toUShort()) || leftUShortBang(2u.toUShort())) return "fail leftUShortBang"
    if (!rightUShortBang(0u.toUShort()) || rightUShortBang(2u.toUShort())) return "fail rightUShortBang"
    if (!leftSigned(0) || leftSigned(1)) return "fail leftSigned"
    if (!rightSigned(0) || rightSigned(1)) return "fail rightSigned"
    if (!leftSignedBang(0) || leftSignedBang(1)) return "fail leftSignedBang"
    if (!rightSignedBang(0) || rightSignedBang(1)) return "fail rightSignedBang"
    return "OK"
}
