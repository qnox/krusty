// FILE: Derived.kt
class Derived : Parent("OK")

fun box(): String = Derived().message

// FILE: Parent.kt
open class Parent(val message: String)
