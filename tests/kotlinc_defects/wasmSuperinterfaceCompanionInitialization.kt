var trace = ""

interface Parent {
    fun defaultMember() {}
    companion object { init { trace += "I" } }
}

class Child : Parent {
    companion object {
        init { trace += "C" }
        fun touch() {}
    }
}

fun box(): String {
    Child.touch()
    return trace
}
