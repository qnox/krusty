// WITH_STDLIB
interface Base {
    override fun toString(): String
}

interface Derived : Base

object DerivedImpl : Derived {
    override fun toString(): String = "OK"
}

class Test : Derived by DerivedImpl

fun box(): String = Test().toString()
