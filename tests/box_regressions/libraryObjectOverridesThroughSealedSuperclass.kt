package fixture

// A library object extending a sealed class and overriding an interface member, which a library
// function reads as a value. The object is admitted with its superclass's constructor, so the
// interface declarations its overrides implement are named with it, as the standard library's and
// kotlinx serialization's `JsonNull` are.
interface Named {
    fun name(): String
}

sealed class Shape(val sides: Int) {
    fun describe(): String = "sides=" + sides
}

object Point : Shape(0), Named {
    override fun name(): String = "point"
}

fun pointName(): String = Point.name() + Point.describe()

fun box(): String {
    if (pointName() != "pointsides=0") return "FAIL: " + pointName()
    return "OK"
}
