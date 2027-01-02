package fixture.unbound

open class Base {
    fun label(): String = "base"
}

class Sub : Base()

fun labelOf(select: (Sub) -> String, value: Sub): String = select(value)

fun viaReference(): String = labelOf(Sub::label, Sub())
