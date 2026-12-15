package powerassert

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

object Suite {
    fun helper(a: String): Int = a.length

    fun checkMember(a: String, b: Int) {
        myAssert(helper(a) == b)
    }

    fun checkExplicitThis(a: String, b: Int) {
        require(this.helper(a) == b)
    }
}

class Holder {
    fun helper(a: String): String = a.trim()

    fun checkMember(a: String, b: String) {
        myAssert(helper(a) == b)
    }
}

fun callHolder(h: Holder, a: String, b: String) {
    h.checkMember(a, b)
}

fun box(): String {
    var result = ""
    try {
        Suite.checkMember("ab", 5)
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        Suite.checkExplicitThis("xyz", 9)
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    return result
}
