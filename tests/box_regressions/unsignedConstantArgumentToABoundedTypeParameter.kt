// WITH_STDLIB

fun <T : UByte> passByte(x: T): T = x

fun <T : UShort> passShort(x: T): T = x

const val LARGE_BYTE: UByte = 200u

fun box(): String {
    if (passByte(200u.toUByte()).toString() != "200") return "fail 1"
    if (passShort(60000u.toUShort()).toString() != "60000") return "fail 2"
    if (passByte(LARGE_BYTE).toString() != "200") return "fail 3"
    return "OK"
}
