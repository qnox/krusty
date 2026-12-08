// A class's `Companion` field and the statics hoisted from its companion stand where the
// `companion object` is declared among the class's properties.

open class Base(val label: String = "") {
    companion object : Base()
}

class Middle(val first: Int) {
    val second = first + 1
    var third = "t"

    companion object {
        val shared = 10
        const val CONSTANT = 20
        private var counter = 0
        fun next(): Int = ++counter
    }

    val last = second * 2
}

class Leading {
    companion object Named {
        val value = 3
    }

    val after = 4
}

fun box(): String {
    if (Base.label != "") return "fail: Base"
    val middle = Middle(1)
    if (middle.second != 2 || middle.third != "t" || middle.last != 4) return "fail: Middle"
    if (Middle.shared + Middle.CONSTANT != 30) return "fail: Middle statics"
    if (Middle.next() != 1 || Middle.next() != 2) return "fail: counter"
    if (Leading.value + Leading().after != 7) return "fail: Leading"
    return "OK"
}
