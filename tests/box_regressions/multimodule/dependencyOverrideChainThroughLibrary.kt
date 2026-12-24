// An override of a dependency member reached through a library class that itself extends a
// dependency class: the source class at the bottom of the chain inherits the member's slot through
// two modules and the overrides, of a function and a property, the middle module declares.

// MODULE: dep
open class Base(val tag: String) {
    open fun name(): String = "base"
    open val label: String get() = "base"
    fun tagged(): String = name() + tag
    fun labelled(): String = label
}

open class Derived(tag: String, val suffix: String) : Base(tag) {
    override fun name(): String = "derived"
    override val label: String get() = "derived"
}

// MODULE: lib(dep)
open class Child(tag: String, suffix: String) : Derived(tag, suffix) {
    override fun name(): String = "child"
    override val label: String get() = "child"
}

// MODULE: main(lib, dep)
class InMain : Child("O", "K")

fun box(): String {
    val child: Base = InMain()
    if (child.tagged() != "childO") return "Fail tagged: ${child.tagged()}"
    if (child.labelled() != "child") return "Fail labelled: ${child.labelled()}"
    if (InMain().suffix != "K") return "Fail suffix: ${InMain().suffix}"
    return child.tag + InMain().suffix
}
