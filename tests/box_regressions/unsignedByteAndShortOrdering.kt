// WITH_STDLIB

fun box(): String {
    val lowByte: UByte = 1u
    val highByte: UByte = 200u
    if (!(lowByte < highByte)) return "fail 1"
    if (highByte <= lowByte) return "fail 2"
    if (!(highByte > lowByte)) return "fail 3"
    if (lowByte >= highByte) return "fail 4"
    if (highByte.compareTo(lowByte) != 1) return "fail 5"
    val lowShort: UShort = 1u
    val highShort: UShort = 60000u
    if (!(lowShort < highShort)) return "fail 6"
    if (highShort <= lowShort) return "fail 7"
    if (!(highShort > lowShort)) return "fail 8"
    if (lowShort >= highShort) return "fail 9"
    if (highShort.compareTo(lowShort) != 1) return "fail 10"
    return "OK"
}
