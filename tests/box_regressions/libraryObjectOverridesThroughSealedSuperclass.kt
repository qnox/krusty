// A library object extending a sealed class and overriding an interface member, which a library
// function reads as a value. The object is admitted with its superclass's constructor, so the
// interface declarations its overrides implement are named with it, as kotlinx serialization's
// `JsonNull` is.
// MODULE: lib
package fixture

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

// MODULE: main(lib)
package fixture

fun box(): String = if (pointName() == "pointsides=0") "OK" else "FAIL: ${pointName()}"
