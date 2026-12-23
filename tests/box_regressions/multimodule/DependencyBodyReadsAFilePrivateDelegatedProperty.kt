// A dependency body reads a top-level property private to its file whose value comes from a
// delegate: the delegate receives a `KProperty` naming that property. On Native and Wasm the body
// is lowered from the library's KLIB, which reaches the property through its file-private getter.
// MODULE: lib
import kotlin.reflect.KProperty

class Named {
    operator fun getValue(owner: Any?, property: KProperty<*>): String = property.name
}

private val LABEL by Named()

private val LOG by lazy { listOf("log", "x") }

fun describe(): String = LABEL + ":" + LOG[0] + LOG.size

// MODULE: main(lib)
fun box(): String {
    val described = describe()
    return if (described == "LABEL:log2") "OK" else "FAIL $described"
}
