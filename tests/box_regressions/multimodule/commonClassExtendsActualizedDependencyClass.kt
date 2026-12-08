// LANGUAGE: +MultiPlatformProjects
// A class of a common fragment extends an `expect` class that an `actual typealias` actualizes with
// a class of a dependency module. The common source selects the `expect` constructor, yet every
// target constructs the dependency class: the super call passes its arguments to the constructor
// the alias target pairs with it, and the class inherits the dependency's members.

// MODULE: dep
open class Base(val tag: String) {
    fun tagged(): String = "base" + tag
}

open class Derived(tag: String, val suffix: String) : Base(tag)

// MODULE: lib-common(dep)
open expect class Alias(tag: String, suffix: String) : Base

open class Child(tag: String, suffix: String) : Alias(tag, suffix)

// MODULE: lib(dep)()(lib-common)
actual typealias Alias = Derived

// MODULE: main(lib, dep)
class InMain : Child("O", "K")

fun box(): String {
    val child: Base = InMain()
    if (child.tagged() != "baseO") return "Fail tagged: ${child.tagged()}"
    if (InMain().suffix != "K") return "Fail suffix: ${InMain().suffix}"
    return child.tag + InMain().suffix
}
