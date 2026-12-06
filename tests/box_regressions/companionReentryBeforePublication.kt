// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks
private var trace = ""
private var captured: Any? = null

private fun remember(value: Any?) {
    captured = value
    trace += if (value == null) "0" else "1"
}

interface Parent {
    fun defaultMember() {}
    companion object {
        init {
            trace += "I"
            remember(Child)
        }
    }
}

class Child : Parent {
    companion object { init { trace += "C" } }
}

fun box(): String {
    val outer = Child
    return if (trace == "I0C" && captured == null && outer === Child) "OK"
    else "trace=$trace recursiveReadWasNull=${captured == null}"
}
