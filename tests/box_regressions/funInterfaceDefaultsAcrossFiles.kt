// A lambda converted to a `fun interface` that another file declares with default members: the
// object takes each default body from the file declaring it, through the interface and through
// the parent declaring the default. Where two inherited declarations of a default meet in a
// diamond, the object takes the one that overrides the other, as every implementor does.
// FILE: interfaces.kt

interface Named {
    fun name(): String = "named"
}

fun interface Greeter : Named {
    fun greet(who: String): String

    fun twice(who: String): String = greet(who) + greet(who)
}

interface Base {
    fun note(): String = "base"
}

interface Refined : Base {
    override fun note(): String = "refined"
}

fun interface Child : Base, Refined {
    fun apply(value: Int): Int
}

// FILE: box.kt

fun box(): String {
    val prefix = "hi "
    val greeter = Greeter { prefix + it }
    if (greeter.greet("a") != "hi a") return "Fail greet: ${greeter.greet("a")}"
    if (greeter.twice("b") != "hi bhi b") return "Fail twice: ${greeter.twice("b")}"
    if (greeter.name() != "named") return "Fail name: ${greeter.name()}"
    val named: Named = greeter
    if (named.name() != "named") return "Fail parent name: ${named.name()}"
    val child = Child { it + 1 }
    if (child.apply(1) != 2) return "Fail apply: ${child.apply(1)}"
    if (child.note() != "refined") return "Fail note: ${child.note()}"
    val base: Base = child
    if (base.note() != "refined") return "Fail base note: ${base.note()}"
    val refined: Refined = child
    if (refined.note() != "refined") return "Fail refined note: ${refined.note()}"
    return "OK"
}
