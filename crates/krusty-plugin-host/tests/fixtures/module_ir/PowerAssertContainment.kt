package powerassert

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

class Bag {
    operator fun contains(value: Int): Boolean = value > 0

    override fun toString(): String = "Bag"
}

fun held(bag: Bag, value: Int) {
    myAssert(value in bag)
}

fun missing(bag: Bag, value: Int) {
    myAssert(value !in bag)
}

fun substring(text: String) {
    myAssert("z" in text)
}

fun inRange(value: Int) {
    myAssert(value in 1..10)
}

fun outsideRange(value: Long) {
    myAssert(value !in 1L..<10L)
}

fun unsigned(value: UInt) {
    myAssert(value in 1u..10u)
}

fun box(): String {
    var result = ""
    try {
        held(Bag(), -1)
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        missing(Bag(), 2)
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    try {
        substring("abc")
    } catch (e: Throwable) {
        result = "$result[3:${e.message}]"
    }
    try {
        inRange(11)
    } catch (e: Throwable) {
        result = "$result[4:${e.message}]"
    }
    try {
        outsideRange(5L)
    } catch (e: Throwable) {
        result = "$result[5:${e.message}]"
    }
    try {
        unsigned(11u)
    } catch (e: Throwable) {
        result = "$result[6:${e.message}]"
    }
    return result
}
