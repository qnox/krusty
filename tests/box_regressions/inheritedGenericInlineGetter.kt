// MODULE: lib
// FILE: base.kt
// An inline property inherited from a generic class binds the class's type parameters from the
// receiver's applied supertype, not from the subclass's own arguments.
open class Base<T>(val stored: T) {
    inline val value: T get() = stored
}

class Derived : Base<String>("OK")

// MODULE: main(lib)
// FILE: main.kt
fun box(): String = Derived().value
