package powerassert

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

fun checkSum(a: Int, b: Int, c: Int) {
    require(a + b == c)
}

fun checkUnaryMul(x: Int, y: Int) {
    require(-x * 2 > y)
}

fun checkMixed(b: Byte, s: Short, c: Char, n: Int, expected: Char) {
    myAssert(b + s == n && c + n == expected)
}

fun checkStringAndBits(prefix: String, mask: Int) {
    require(prefix + mask == "ok" && (mask and 3) shl 1 == 4)
}

fun box(): String {
    var result = ""
    try {
        checkSum(2, 3, 6)
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        checkUnaryMul(4, 0)
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    try {
        checkMixed(2, 3, 'a', 1, 'z')
    } catch (e: Throwable) {
        result = "$result[3:${e.message}]"
    }
    try {
        checkStringAndBits("ok", 1)
    } catch (e: Throwable) {
        result = "$result[4:${e.message}]"
    }
    return result
}
