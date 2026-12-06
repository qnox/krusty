open class Base {
    open fun setup() {}
    init { setup() }
}

class Derived : Base() {
    override fun setup() {
        x = 4
        name = "set"
    }

    var x = 0
    var name: String? = null
}

fun box(): String {
    val d = Derived()
    return "${d.x} ${d.name}"
}
