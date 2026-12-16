// MODULE: lib
// A class of another module declares an inline member next to an ordinary one. The inline member
// keeps its body as the template each call expands, and no target emits a function for it, so the
// class's table has no slot a function could fill for it: the ordinary member still dispatches and
// the inline member expands at its call.
class Queue {
    private var stored = 0

    fun put(value: Int) {
        stored += value
    }

    fun size(): Int = stored

    inline fun <T> withState(block: (Int) -> T): T = block(size())
}

// MODULE: main(lib)
fun box(): String {
    val queue = Queue()
    queue.put(2)
    queue.put(3)
    val doubled = queue.withState { it * 2 }
    return if (queue.size() == 5 && doubled == 10) "OK" else "size=${queue.size()} doubled=$doubled"
}
