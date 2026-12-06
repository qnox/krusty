var trace = ""
var captured: Any? = null

fun remember(value: Any?) {
    captured = value
    trace += if (value == null) "0" else "1"
}

open class Parent {
    companion object {
        init {
            trace += "I"
            remember(Child)
        }
    }
}

class Child : Parent() {
    companion object { init { trace += "C" } }
}

fun box(): String {
    val outer = Child
    return "$trace:${outer === captured}"
}
