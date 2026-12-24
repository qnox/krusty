// LANGUAGE: +MultiPlatformProjects
// A class of a common fragment extends a generic `expect` class that an `actual typealias`
// actualizes with a generic library class. The `expect` constructor pairs with the alias target's
// constructor whose parameters match once the formals of both classes are written as the alias's.

// MODULE: dep
open class Holder<X>(val value: X) {
    fun get(): X = value
}

open class Sub<X>(value: X) : Holder<X>(value)

// MODULE: lib-common(dep)
open expect class Box<X>(value: X) : Holder<X>

open class Child(value: String) : Box<String>(value)

// MODULE: lib(dep)()(lib-common)
actual typealias Box<X> = Sub<X>

// MODULE: main(lib, dep)
class InMain : Child("OK")

fun box(): String {
    val boxed: Holder<String> = InMain()
    return boxed.get()
}
