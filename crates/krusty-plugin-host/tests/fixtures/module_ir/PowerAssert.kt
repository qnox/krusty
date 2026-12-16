package powerassert

fun checkBool(flag: Boolean) {
    require(flag)
}

fun checkEq(a: Int, b: Int) {
    require(a == b)
}

fun checkNeq(a: Int, b: Int) {
    require(a != b)
}

fun checkLt(a: Int, b: Int) {
    require(a < b)
}

fun checkMixedLt(a: Int, b: Long) {
    require(a < b)
}

fun checkStringLt(a: String, b: String) {
    require(a < b)
}

fun checkBoolLt(a: Boolean, b: Boolean) {
    require(a < b)
}

fun checkCharLt(a: Char, b: Char) {
    require(a < b)
}

fun checkDoubleLt(a: Double, b: Double) {
    require(a < b)
}

fun checkFloatLt(a: Float, b: Float) {
    require(a < b)
}

fun checkByteShortLt(a: Byte, b: Short) {
    require(a < b)
}

fun checkAnd(a: Boolean, b: Boolean) {
    require(a && b)
}

fun checkOr(a: Boolean, b: Boolean) {
    require(a || b)
}

fun checkCall(s: String) {
    require(s.trim() == "ok")
}

fun checkProp(s: String) {
    require(s.length == 3)
}

fun checkState(x: Int) {
    check(x == 42)
}

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

fun checkCustom(a: Int, b: Int) {
    myAssert(a == b)
}

fun box(): String {
    var result = ""
    try {
        checkBool(false)
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        checkEq(1, 2)
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    try {
        checkNeq(5, 5)
    } catch (e: Throwable) {
        result = "$result[3:${e.message}]"
    }
    try {
        checkLt(9, 4)
    } catch (e: Throwable) {
        result = "$result[4:${e.message}]"
    }
    try {
        checkAnd(true, false)
    } catch (e: Throwable) {
        result = "$result[5:${e.message}]"
    }
    try {
        checkOr(false, false)
    } catch (e: Throwable) {
        result = "$result[6:${e.message}]"
    }
    try {
        checkCall("  nope ")
    } catch (e: Throwable) {
        result = "$result[7:${e.message}]"
    }
    try {
        checkProp("ab")
    } catch (e: Throwable) {
        result = "$result[8:${e.message}]"
    }
    try {
        checkState(7)
    } catch (e: Throwable) {
        result = "$result[9:${e.message}]"
    }
    try {
        checkCustom(3, 4)
    } catch (e: Throwable) {
        result = "$result[10:${e.message}]"
    }
    try {
        checkMixedLt(9, 4L)
    } catch (e: Throwable) {
        result = "$result[11:${e.message}]"
    }
    try {
        checkStringLt("z", "a")
    } catch (e: Throwable) {
        result = "$result[12:${e.message}]"
    }
    try {
        checkBoolLt(true, false)
    } catch (e: Throwable) {
        result = "$result[13:${e.message}]"
    }
    try {
        checkCharLt('z', 'a')
    } catch (e: Throwable) {
        result = "$result[14:${e.message}]"
    }
    try {
        checkDoubleLt(2.5, 1.25)
    } catch (e: Throwable) {
        result = "$result[15:${e.message}]"
    }
    try {
        checkFloatLt(3.5f, 1.5f)
    } catch (e: Throwable) {
        result = "$result[16:${e.message}]"
    }
    try {
        checkByteShortLt(7, 3)
    } catch (e: Throwable) {
        result = "$result[17:${e.message}]"
    }
    return result
}
