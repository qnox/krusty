// A class extending `AbstractCoroutineContextElement` inherits `CoroutineContext.Element.get`
// through it. A call through the element's own type, or through the class's, names that
// declaration, and the class answers it with the key comparison the default makes.
// MODULE: lib
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext

class Named(val name: String) : AbstractCoroutineContextElement(Named) {
    companion object Key : CoroutineContext.Key<Named>
}

// MODULE: main(lib)
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext

class Labelled(val label: String) : AbstractCoroutineContextElement(Labelled) {
    companion object Key : CoroutineContext.Key<Labelled>
}

fun same(first: Any?, second: Any?): Boolean = first === second

fun box(): String {
    val named = Named("lib")
    if (!same(named[Named], named)) return "FAIL: library class own key"
    if (named[ContinuationInterceptor] != null) return "FAIL: library class foreign key"
    val labelled = Labelled("main")
    if (!same(labelled[Labelled], labelled)) return "FAIL: source class own key"
    if (labelled[ContinuationInterceptor] != null) return "FAIL: source class foreign key"
    val element: CoroutineContext.Element = labelled
    if (!same(element[Labelled], labelled)) return "FAIL: through the element type"
    val both = named + labelled
    if (!same(both[Named], named)) return "FAIL: combined library key"
    if (!same(both[Labelled], labelled)) return "FAIL: combined source key"
    if (both[ContinuationInterceptor] != null) return "FAIL: combined foreign key"
    return "OK"
}
