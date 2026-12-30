// WITH_STDLIB
interface Plain
interface Redeclares {
    override fun toString(): String
    override fun hashCode(): Int
}

interface Both : Plain, Redeclares
interface Reversed : Redeclares, Plain

class Value : Both, Reversed {
    override fun toString() = "OK"
    override fun hashCode() = 1
}

interface RedeclaresAll {
    override fun equals(other: Any?): Boolean
    override fun hashCode(): Int
    override fun toString(): String
}

data class Data(val number: Int) : RedeclaresAll

fun both(value: Both) = value.toString() + value.hashCode()
fun reversed(value: Reversed) = value.toString() + value.hashCode()

fun box(): String {
    val result = both(Value()) + reversed(Value())
    return if (result == "OK1OK1" && Data(1) == Data(1)) "OK" else result
}
