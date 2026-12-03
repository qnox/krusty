// A bare `is Child` on `Base<T>?` instantiates the nested class's type parameter as the outer
// class's type parameter, so `Holder<T>` on the smart cast is that same argument.
class Holder<T>(val value: T)

class Outer<T> {
    open class Base<T>
    class Child<T>(val root: Holder<T>) : Base<T>()

    fun use(next: Base<T>?): T? {
        if (next is Child) return accept(next.root)
        return null
    }

    fun accept(root: Holder<T>): T = root.value
}

fun box(): String {
    val outer = Outer<String>()
    if (outer.use(null) != null) return "null"
    return outer.use(Outer.Child(Holder("OK"))) ?: "fail"
}
