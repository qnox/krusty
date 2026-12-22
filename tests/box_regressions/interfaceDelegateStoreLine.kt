interface Source {
    fun value(): String
}

class Impl : Source {
    override fun value(): String = "OK"
}

class Delegated(source: Source)
    : Source
    by source

fun box(): String = Delegated(Impl()).value()

open class Parent(text: String)
class Delegating(value: String) : Parent(value),
    Source
    by Impl()
