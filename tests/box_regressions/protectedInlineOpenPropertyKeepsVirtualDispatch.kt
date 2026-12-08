// WITH_STDLIB
// MODULE: lib
package open.base

abstract class Labelled {
    protected open var label: String = "base"
    protected open val tag: String = "t-base"

    protected inline fun describe(): String {
        label += "!"
        return label + "/" + tag
    }
}

// MODULE: main(lib)
package open.sub

import open.base.*

class Derived : Labelled() {
    private var stored = "derived"

    override var label: String
        get() = stored
        set(value) {
            stored = value
        }

    override val tag: String
        get() = "t-derived"

    fun run(): String = describe()
}

fun box(): String {
    val result = Derived().run()
    if (result != "derived!/t-derived") return "fail: " + result
    return "OK"
}
