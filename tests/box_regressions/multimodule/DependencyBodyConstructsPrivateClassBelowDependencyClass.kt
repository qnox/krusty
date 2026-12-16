// A library body constructs a class private to its library whose superclass is an abstract class
// of another library: the private class's constructor delegates to the dependency's constructor,
// on every lane (on Native and Wasm the bodies are lowered from the libraries' KLIBs).
// MODULE: base
abstract class Tagged<T> {
    private val tags = ArrayList<T>()

    protected fun push(tag: T) {
        tags.add(tag)
    }

    fun depth(): Int = tags.size
}

abstract class Named : Tagged<String>() {
    protected fun enter(name: String) = push(name)
}

// MODULE: lib(base)
private abstract class Tree(val root: Int) : Named() {
    fun visit(): Int {
        enter("root")
        return root + depth()
    }
}

private class Leaf(root: Int) : Tree(root)

fun visitTree(root: Int): Int = Leaf(root).visit()

// MODULE: main(lib, base)
fun box(): String {
    val visited = visitTree(41)
    return if (visited == 42) "OK" else visited.toString()
}
