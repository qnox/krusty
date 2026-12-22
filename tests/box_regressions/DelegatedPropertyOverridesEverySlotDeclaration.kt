// A forwarder generated for a delegated property replaces every declaration of its slot, not only
// the nearest one: reading `size` through `Collection` reaches the delegate when the delegating
// class's interface redeclares the property.
interface Box<T> : List<T>

class Pair2 : Box<String>, AbstractList<String>() {
    override fun get(index: Int): String = if (index == 0) "O" else "K"
    override val size: Int get() = 2
}

class Forwarding(box: Box<String>) : Box<String> by box

fun count(collection: Collection<*>): Int = collection.size

fun box(): String {
    val forwarding = Forwarding(Pair2())
    if (count(forwarding) != 2) return "fail size through Collection: ${count(forwarding)}"
    if (forwarding.size != 2) return "fail size through List: ${forwarding.size}"
    if (forwarding[0] + forwarding[1] != "OK") return "fail elements"
    return "OK"
}
