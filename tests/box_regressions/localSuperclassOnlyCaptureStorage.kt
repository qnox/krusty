fun forwardedSingle(x: String): String {
    open class Base {
        open fun value(): String = x
    }
    class Derived : Base()
    return Derived().value()
}

fun forwardedAndStored(a: String, b: String): String {
    open class Base {
        open fun first(): String = a + b
    }
    class Derived : Base() {
        fun second(): String = b
    }
    val d = Derived()
    return d.first() + d.second()
}

fun anonymousForwarded(x: String): String {
    open class Base {
        open fun value(): String = x
    }
    val obj = object : Base() {}
    return obj.value()
}

fun forwardedAndConstructedInMember(x: String): String {
    open class Base {
        open fun value(): String = x
    }
    class Derived : Base() {
        fun fresh(): Base = Base()
    }
    return Derived().fresh().value()
}

fun secondarySuperDelegation(x: String): String {
    open class Base(val tag: String) {
        open fun value(): String = tag + x
    }
    class Derived : Base {
        constructor(tag: String) : super(tag)
    }
    return Derived("S").value()
}

fun threeLevelHierarchy(x: String): String {
    open class Base {
        open fun value(): String = x
    }
    open class Mid : Base()
    class Sub : Mid()
    return Sub().value()
}

fun box(): String {
    if (forwardedSingle("A") != "A") return "fail1"
    if (forwardedAndStored("B", "C") != "BCC") return "fail2"
    if (anonymousForwarded("D") != "D") return "fail3"
    if (forwardedAndConstructedInMember("E") != "E") return "fail4"
    if (secondarySuperDelegation("F") != "SF") return "fail5"
    if (threeLevelHierarchy("G") != "G") return "fail6"
    return "OK"
}
