package powerassert

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

interface Shape

class Circle : Shape {
    val radius: Int = 1

    override fun toString(): String = "Circle"
}

fun sized(value: Any) {
    myAssert(value is String && value.length > 3)
}

fun round(shape: Shape) {
    myAssert((shape as Circle).radius > 1)
}

fun named(value: Any) {
    myAssert((value as? String) == "name")
}

fun box(): String {
    var result = ""
    try {
        sized("ab")
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        round(Circle())
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    try {
        named("other")
    } catch (e: Throwable) {
        result = "$result[3:${e.message}]"
    }
    return result
}
