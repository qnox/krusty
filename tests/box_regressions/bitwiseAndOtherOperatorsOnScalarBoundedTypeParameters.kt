// WITH_STDLIB
// Bitwise and Boolean operators, conversions, string concatenation, ranges, indexing and `when`
// read a value of a scalar-bounded type parameter as that scalar.
fun <T : Byte> toLByte(x: T): Long = x.toLong()
fun <T : Byte> strByte(x: T): String = "v=" + x
fun <T : Byte> tmplByte(x: T): String = "$x"
fun <T : Short> toLShort(x: T): Long = x.toLong()
fun <T : Short> strShort(x: T): String = "v=" + x
fun <T : Short> tmplShort(x: T): String = "$x"
fun <T : Int> toLInt(x: T): Long = x.toLong()
fun <T : Int> strInt(x: T): String = "v=" + x
fun <T : Int> tmplInt(x: T): String = "$x"
fun <T : Long> toLLong(x: T): Long = x.toLong()
fun <T : Long> strLong(x: T): String = "v=" + x
fun <T : Long> tmplLong(x: T): String = "$x"
fun <T : Float> toLFloat(x: T): Long = x.toLong()
fun <T : Float> strFloat(x: T): String = "v=" + x
fun <T : Float> tmplFloat(x: T): String = "$x"
fun <T : Double> toLDouble(x: T): Long = x.toLong()
fun <T : Double> strDouble(x: T): String = "v=" + x
fun <T : Double> tmplDouble(x: T): String = "$x"
fun <T : Int> andIntIntL(x: T, y: Int): Int = x and y
fun <T : Int> andIntIntR(x: Int, y: T): Int = x and y
fun <T : Int, U : Int> andIntIntB(x: T, y: U): Int = x and y
fun <T : Int> orIntIntL(x: T, y: Int): Int = x or y
fun <T : Int> orIntIntR(x: Int, y: T): Int = x or y
fun <T : Int, U : Int> orIntIntB(x: T, y: U): Int = x or y
fun <T : Int> xorIntIntL(x: T, y: Int): Int = x xor y
fun <T : Int> xorIntIntR(x: Int, y: T): Int = x xor y
fun <T : Int, U : Int> xorIntIntB(x: T, y: U): Int = x xor y
fun <T : Int> shlIntT(x: T): Int = x shl 3
fun <T : Int> shlIntC(x: Int, n: T): Int = x shl n
fun <T : Int, U : Int> shlIntB(x: T, n: U): Int = x shl n
fun <T : Int> shrIntT(x: T): Int = x shr 3
fun <T : Int> shrIntC(x: Int, n: T): Int = x shr n
fun <T : Int, U : Int> shrIntB(x: T, n: U): Int = x shr n
fun <T : Int> ushrIntT(x: T): Int = x ushr 3
fun <T : Int> ushrIntC(x: Int, n: T): Int = x ushr n
fun <T : Int, U : Int> ushrIntB(x: T, n: U): Int = x ushr n
fun <T : Int> invInt(x: T): Int = x.inv()
fun <T : Long> andLongLongL(x: T, y: Long): Long = x and y
fun <T : Long> andLongLongR(x: Long, y: T): Long = x and y
fun <T : Long, U : Long> andLongLongB(x: T, y: U): Long = x and y
fun <T : Long> orLongLongL(x: T, y: Long): Long = x or y
fun <T : Long> orLongLongR(x: Long, y: T): Long = x or y
fun <T : Long, U : Long> orLongLongB(x: T, y: U): Long = x or y
fun <T : Long> xorLongLongL(x: T, y: Long): Long = x xor y
fun <T : Long> xorLongLongR(x: Long, y: T): Long = x xor y
fun <T : Long, U : Long> xorLongLongB(x: T, y: U): Long = x xor y
fun <T : Long> shlLongT(x: T): Long = x shl 3
fun <T : Int> shlLongC(x: Long, n: T): Long = x shl n
fun <T : Long, U : Int> shlLongB(x: T, n: U): Long = x shl n
fun <T : Long> shrLongT(x: T): Long = x shr 3
fun <T : Int> shrLongC(x: Long, n: T): Long = x shr n
fun <T : Long, U : Int> shrLongB(x: T, n: U): Long = x shr n
fun <T : Long> ushrLongT(x: T): Long = x ushr 3
fun <T : Int> ushrLongC(x: Long, n: T): Long = x ushr n
fun <T : Long, U : Int> ushrLongB(x: T, n: U): Long = x ushr n
fun <T : Long> invLong(x: T): Long = x.inv()
fun <T : Boolean> band(x: T, y: T): Boolean = x && y
fun <T : Boolean> bor(x: T, y: T): Boolean = x || y
fun <T : Boolean> booland(x: T, y: T): Boolean = x and y
fun <T : Boolean> boolor(x: T, y: T): Boolean = x or y
fun <T : Boolean> boolxor(x: T, y: T): Boolean = x xor y
fun <T : Boolean> bnot(x: T): Boolean = !x
fun <T : Boolean> bif(x: T): Int = if (x) 1 else 2
fun <T : Char> cplusT(x: T): Char = x + 1
fun <T : Int> cplusN(x: Char, n: T): Char = x + n
fun <T : Char> cminus(x: T, y: T): Int = x - y
fun <T : Char> cless(x: T, y: T): Boolean = x < y
fun <T : Char> ccode(x: T): Int = x.code
fun <T : Char> cstr(x: T): String = "c=" + x
fun <T : Int> rng(x: T, y: T): Int { var s = 0; for (i in x..y) s += i; return s }
fun <T : Long> untl(x: T, y: T): Long { var s = 0L; for (i in x until y) s += i; return s }
fun <T : Int> aug(x: T): Long { var v = 1L; v += x; return v }
fun <T : Int> arr(x: T): Int = IntArray(x)[x - 1]
fun <T : Int> whn(x: T): String = when (x) { 1 -> "a"; in 2..5 -> "b"; else -> "c" }
fun <T : Int, U : T> twoB(x: U): Long = x + 2L
fun <T : UByte> ustrUByte(x: T): String = "v=" + x
fun <T : UByte> utoLUByte(x: T): Long = x.toLong()
fun <T : UShort> ustrUShort(x: T): String = "v=" + x
fun <T : UShort> utoLUShort(x: T): Long = x.toLong()
fun <T : UInt> ustrUInt(x: T): String = "v=" + x
fun <T : UInt> utoLUInt(x: T): Long = x.toLong()
fun <T : ULong> ustrULong(x: T): String = "v=" + x
fun <T : ULong> utoLULong(x: T): Long = x.toLong()
fun <T : Int> whnLiterals(x: T): String = when (x) { 1 -> "a"; 3 -> "b"; else -> "c" }
fun <T : Char> whnChar(x: T): String = when (x) { 'a' -> "a"; else -> "c" }
fun <T : Boolean> whnBoolean(x: T): String = when (x) { true -> "t"; else -> "f" }
fun <T : Float> whnFloat(x: T): String = when (x) { 1.5f -> "a"; else -> "c" }
fun <T : Long> whnLong(x: T): String = when (x) { 5L -> "a"; else -> "c" }

fun box(): String {
    if ("" + toLByte(7.toByte()) != "7") return "fail toLByte"
    if ("" + strByte(7.toByte()) != "v=7") return "fail strByte"
    if ("" + tmplByte(7.toByte()) != "7") return "fail tmplByte"
    if ("" + toLShort(300.toShort()) != "300") return "fail toLShort"
    if ("" + strShort(300.toShort()) != "v=300") return "fail strShort"
    if ("" + tmplShort(300.toShort()) != "300") return "fail tmplShort"
    if ("" + toLInt(100000) != "100000") return "fail toLInt"
    if ("" + strInt(100000) != "v=100000") return "fail strInt"
    if ("" + tmplInt(100000) != "100000") return "fail tmplInt"
    if ("" + toLLong(5000000000L) != "5000000000") return "fail toLLong"
    if ("" + strLong(5000000000L) != "v=5000000000") return "fail strLong"
    if ("" + tmplLong(5000000000L) != "5000000000") return "fail tmplLong"
    if ("" + toLFloat(1.5f) != "1") return "fail toLFloat"
    if ("" + strFloat(1.5f) != "v=1.5") return "fail strFloat"
    if ("" + tmplFloat(1.5f) != "1.5") return "fail tmplFloat"
    if ("" + toLDouble(2.25) != "2") return "fail toLDouble"
    if ("" + strDouble(2.25) != "v=2.25") return "fail strDouble"
    if ("" + tmplDouble(2.25) != "2.25") return "fail tmplDouble"
    if ("" + andIntIntL(100000, 30000) != "1056") return "fail andIntIntL"
    if ("" + andIntIntR(100000, 30000) != "1056") return "fail andIntIntR"
    if ("" + andIntIntB(100000, 30000) != "1056") return "fail andIntIntB"
    if ("" + orIntIntL(100000, 30000) != "128944") return "fail orIntIntL"
    if ("" + orIntIntR(100000, 30000) != "128944") return "fail orIntIntR"
    if ("" + orIntIntB(100000, 30000) != "128944") return "fail orIntIntB"
    if ("" + xorIntIntL(100000, 30000) != "127888") return "fail xorIntIntL"
    if ("" + xorIntIntR(100000, 30000) != "127888") return "fail xorIntIntR"
    if ("" + xorIntIntB(100000, 30000) != "127888") return "fail xorIntIntB"
    if ("" + shlIntT(100000) != "800000") return "fail shlIntT"
    if ("" + shlIntC(100000, 3) != "800000") return "fail shlIntC"
    if ("" + shlIntB(100000, 3) != "800000") return "fail shlIntB"
    if ("" + shrIntT(100000) != "12500") return "fail shrIntT"
    if ("" + shrIntC(100000, 3) != "12500") return "fail shrIntC"
    if ("" + shrIntB(100000, 3) != "12500") return "fail shrIntB"
    if ("" + ushrIntT(100000) != "12500") return "fail ushrIntT"
    if ("" + ushrIntC(100000, 3) != "12500") return "fail ushrIntC"
    if ("" + ushrIntB(100000, 3) != "12500") return "fail ushrIntB"
    if ("" + invInt(100000) != "-100001") return "fail invInt"
    if ("" + andLongLongL(5000000000L, 3000000000L) != "570446336") return "fail andLongLongL"
    if ("" + andLongLongR(5000000000L, 3000000000L) != "570446336") return "fail andLongLongR"
    if ("" + andLongLongB(5000000000L, 3000000000L) != "570446336") return "fail andLongLongB"
    if ("" + orLongLongL(5000000000L, 3000000000L) != "7429553664") return "fail orLongLongL"
    if ("" + orLongLongR(5000000000L, 3000000000L) != "7429553664") return "fail orLongLongR"
    if ("" + orLongLongB(5000000000L, 3000000000L) != "7429553664") return "fail orLongLongB"
    if ("" + xorLongLongL(5000000000L, 3000000000L) != "6859107328") return "fail xorLongLongL"
    if ("" + xorLongLongR(5000000000L, 3000000000L) != "6859107328") return "fail xorLongLongR"
    if ("" + xorLongLongB(5000000000L, 3000000000L) != "6859107328") return "fail xorLongLongB"
    if ("" + shlLongT(5000000000L) != "40000000000") return "fail shlLongT"
    if ("" + shlLongC(5000000000L, 3) != "40000000000") return "fail shlLongC"
    if ("" + shlLongB(5000000000L, 3) != "40000000000") return "fail shlLongB"
    if ("" + shrLongT(5000000000L) != "625000000") return "fail shrLongT"
    if ("" + shrLongC(5000000000L, 3) != "625000000") return "fail shrLongC"
    if ("" + shrLongB(5000000000L, 3) != "625000000") return "fail shrLongB"
    if ("" + ushrLongT(5000000000L) != "625000000") return "fail ushrLongT"
    if ("" + ushrLongC(5000000000L, 3) != "625000000") return "fail ushrLongC"
    if ("" + ushrLongB(5000000000L, 3) != "625000000") return "fail ushrLongB"
    if ("" + invLong(5000000000L) != "-5000000001") return "fail invLong"
    if ("" + band(true, false) != "false") return "fail band"
    if ("" + bor(true, false) != "true") return "fail bor"
    if ("" + booland(true, false) != "false") return "fail booland"
    if ("" + boolor(true, false) != "true") return "fail boolor"
    if ("" + boolxor(true, false) != "true") return "fail boolxor"
    if ("" + bnot(true) != "false") return "fail bnot"
    if ("" + bif(true) != "1") return "fail bif"
    if ("" + cplusT('a') != "b") return "fail cplusT"
    if ("" + cplusN('a', 2) != "c") return "fail cplusN"
    if ("" + cminus('d', 'a') != "3") return "fail cminus"
    if ("" + cless('a', 'd') != "true") return "fail cless"
    if ("" + ccode('a') != "97") return "fail ccode"
    if ("" + cstr('a') != "c=a") return "fail cstr"
    if ("" + rng(1, 4) != "10") return "fail rng"
    if ("" + untl(1L, 4L) != "6") return "fail untl"
    if ("" + aug(5) != "6") return "fail aug"
    if ("" + arr(3) != "0") return "fail arr"
    if ("" + whn(3) != "b") return "fail whn"
    if ("" + twoB(3) != "5") return "fail twoB"
    if ("" + ustrUByte(200u.toUByte()) != "v=200") return "fail ustrUByte"
    if ("" + utoLUByte(200u.toUByte()) != "200") return "fail utoLUByte"
    if ("" + ustrUShort(60000u.toUShort()) != "v=60000") return "fail ustrUShort"
    if ("" + utoLUShort(60000u.toUShort()) != "60000") return "fail utoLUShort"
    if ("" + ustrUInt(4000000000u) != "v=4000000000") return "fail ustrUInt"
    if ("" + utoLUInt(4000000000u) != "4000000000") return "fail utoLUInt"
    if ("" + ustrULong(10000000000000000000uL) != "v=10000000000000000000") return "fail ustrULong"
    if ("" + utoLULong(10000000000000000000uL) != "-8446744073709551616") return "fail utoLULong"
    if (whnLiterals(3) != "b") return "fail whnLiterals"
    if (whnChar('a') != "a") return "fail whnChar"
    if (whnBoolean(true) != "t") return "fail whnBoolean"
    if (whnFloat(1.5f) != "a") return "fail whnFloat"
    if (whnLong(5L) != "a") return "fail whnLong"
    return "OK"
}
