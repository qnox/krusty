// A class extending a library class that inherits an interface default (`Element.fold`), combined
// with another context through `CoroutineContext.plus`: the library's `plus` body calls `fold`, so
// the default the constructed class inherits is reached only through a library body.
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext

class Name(val name: String) : AbstractCoroutineContextElement(Name) {
    companion object Key : CoroutineContext.Key<Name>
}

class Tag(val tag: String) : AbstractCoroutineContextElement(Tag) {
    companion object Key : CoroutineContext.Key<Tag>
}

fun box(): String {
    val combined = Name("n") + Tag("t")
    if ((combined[Name] as Name).name != "n") return "fail: name"
    if ((combined[Tag] as Tag).tag != "t") return "fail: tag"
    val count = combined.fold(0) { acc, _ -> acc + 1 }
    if (count != 2) return "fail: count $count"
    val replaced = combined + Name("m")
    if ((replaced[Name] as Name).name != "m") return "fail: replaced"
    if (replaced.fold(0) { acc, _ -> acc + 1 } != 2) return "fail: replaced count"
    return "OK"
}
