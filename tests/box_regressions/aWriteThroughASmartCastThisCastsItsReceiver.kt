// A write through `this` narrowed by a type check stores into the subtype, so the receiver is cast
// for every form of the write, not only for a read.
open class Base {
    fun grow(): Base {
        if (this is Stack) {
            entries = entries + "a"
            this.entries = this.entries + "b"
            size++
            size += 1
            this.size += 1
        }
        return this
    }
}

// A property the declaring class already has needs no cast, a `val` initialized here included.
open class Root {
    val x: String
    val y: String

    init {
        this as Leaf
        x = "O"
        this.y = "K"
    }
}

class Leaf : Root()

class Stack : Base() {
    var entries: String = ""
    var size: Int = 0
}

fun Base.rename() {
    if (this is Stack) {
        entries = entries + "c"
        this.size = size + 1
    }
}

fun box(): String {
    val stack = Stack()
    stack.grow()
    stack.rename()
    val leaf = Leaf()
    if (leaf.x + leaf.y != "OK") return "leaf ${leaf.x}${leaf.y}"
    if (stack.size != 4) return "size ${stack.size}"
    return if (stack.entries == "abc") "OK" else stack.entries
}
