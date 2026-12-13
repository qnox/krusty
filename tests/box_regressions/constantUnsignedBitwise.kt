// WITH_STDLIB
// LANGUAGE: +IntrinsicConstEvaluation

const val CODE = Char(65)
const val UNSIGNED_AND = 0xffu and 0x3cu
const val UNSIGNED_OR = 0xf0u or 0x3cu
const val UNSIGNED_XOR = 0xf0u xor 0x3cu
const val LONG_AND = 0xffuL and 0x3cuL
const val LONG_OR = 0xf0uL or 0x3cuL
const val LONG_XOR = 0xf0uL xor 0x3cuL

fun box(): String {
    if (CODE != 'A') return "Char(Int)"
    if (UNSIGNED_AND != 0x3cu || UNSIGNED_OR != 0xfcu || UNSIGNED_XOR != 0xccu) return "UInt"
    if (LONG_AND != 0x3cuL || LONG_OR != 0xfcuL || LONG_XOR != 0xccuL) return "ULong"
    return "OK"
}
