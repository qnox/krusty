// A class both a program's roots and the runtime's exported hook reach is realized once, with the
// members of both: `AtomicReference.store` is called by the program and `lazy` reaches it through
// its own library body.
import kotlin.concurrent.atomics.AtomicReference
import kotlin.concurrent.atomics.ExperimentalAtomicApi

@OptIn(ExperimentalAtomicApi::class)
fun box(): String {
    val reference = AtomicReference("a")
    reference.store("b")
    if (reference.load() != "b") return "store: ${reference.load()}"
    val lazily by lazy { reference.load() + "!" }
    if (lazily != "b!") return "lazy: $lazily"
    return "OK"
}
