// A library member constructs a class private to its enclosing class whose constructor takes a
// class private to the same enclosing class and one private to the file (kotlinx.coroutines'
// `JobSupport` completes a child with `ChildCompletion(parent, state: Finishing, child:
// ChildHandleNode, ...)`). On Native and Wasm the body is lowered from the library's KLIB, where a
// class private to its file has a file-local signature while its provider names it by its
// qualified name.
// MODULE: lib
abstract class Node {
    abstract fun invoke(cause: String?): String
}

private class Handle(val id: Int)

class Support {
    private class Finishing(val label: String)

    private class Completion(
        private val parent: Support,
        private val state: Finishing,
        private val child: Handle,
        private val extra: Any?,
    ) : Node() {
        override fun invoke(cause: String?): String = parent.complete(state, child, extra, cause)
    }

    private fun complete(state: Finishing, child: Handle, extra: Any?, cause: String?): String =
        state.label + ":" + child.id + ":" + extra + ":" + cause

    fun child(label: String): Node = Completion(this, Finishing(label), Handle(3), 7)
}

// MODULE: main(lib)
fun box(): String {
    val result = Support().child("done").invoke("none")
    return if (result == "done:3:7:none") "OK" else result
}
