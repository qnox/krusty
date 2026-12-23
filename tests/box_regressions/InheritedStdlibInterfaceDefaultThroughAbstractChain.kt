import kotlin.coroutines.CoroutineContext

interface Marker {
    fun mark(): String
}

object Tag : CoroutineContext.Key<Tagged>

abstract class Tagged : CoroutineContext.Element {
    override val key: CoroutineContext.Key<*> get() = Tag
}

abstract class Scheduled : Tagged(), Marker

class Leaf : Scheduled() {
    override fun mark(): String = "leaf"
}

fun box(): String {
    val element: CoroutineContext.Element = Leaf()
    if (element.get(Tag) !== element) return "fail get"
    if (element.minusKey(Tag) !== kotlin.coroutines.EmptyCoroutineContext) return "fail minusKey"
    if ((element as Marker).mark() != "leaf") return "fail mark"
    if (element.fold("") { acc, e -> acc + (e is Leaf) } != "true") return "fail fold"
    return "OK"
}
