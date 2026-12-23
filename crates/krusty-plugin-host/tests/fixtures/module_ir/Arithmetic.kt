package arith

fun ints(a: Int, b: Int): Int {
    val s = a + b
    val d = a - b
    val p = a * b
    val q = a / b
    val r = a % b
    val u = -a
    val pos = +b
    val bw = (a and b) or (a xor b)
    val sh = (a shl 1) shr 1
    val ush = a ushr 1
    val inv = a.inv()
    return s + d + p + q + r + u + pos + bw + sh + ush + inv
}

fun mixed(b: Byte, s: Short, i: Int, l: Long, f: Float, d: Double): Double {
    val bs = b + s
    val il = i + l
    val fd = f + d
    val negB = -b
    val posS = +s
    val negD = -d
    return bs + il + fd + negB + posS + negD
}

fun longs(x: Long, y: Long): Long {
    val bw = (x and y) or (x xor y)
    val sh = ((x shl 2) shr 1) ushr 1
    val inv = x.inv()
    return bw + sh + inv
}

fun chars(c: Char, c2: Char, n: Int): Int {
    val next = c + n
    val prev = next - n
    return prev - c2
}

fun strings(s: String, sOpt: String?, n: Int): String = (s + n) + s.plus(n) + (sOpt + n)

fun explicit(a: Int, b: Int, flag: Boolean): Int {
    val x = a.plus(b).and(b)
    val y = a.unaryMinus()
    val z = if (flag.not()) x else y
    return z
}

fun bools(a: Boolean, b: Boolean): Boolean = (!a and (a or b)) xor b

fun floatEquality(f1: Float, f2: Float, d1: Double, d2: Double): Boolean =
    (f1 == f2) || (f1 != f2) || (d1 == d2) || (d1 != d2)
