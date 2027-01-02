// A `try` assigned to a variable of a wider declared type is converted to that type per branch,
// while the variable is smart cast to the type its branches join to.
interface Base

interface Named : Base {
    fun name(): String
}

class First : Named {
    override fun name(): String = "OK"
}

class Second : Named {
    override fun name(): String = "Fail second"
}

fun <T : Named> make(): T {
    return First() as T
}

class Boom : Throwable("")

fun box(): String {
    val value: Base
    value = try {
        make()
    } catch (e: Boom) {
        Second()
    }
    return value.name()
}
