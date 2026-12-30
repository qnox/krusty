// A dependency body reads a property of a class private to its file whose value comes from a
// delegate: the delegate receives a `KProperty` naming that member. On Native and Wasm the body
// is lowered from the library's KLIB, which reaches the property through the class's file-local
// getter.
// MODULE: lib
import kotlin.reflect.KProperty

class Named {
    operator fun getValue(owner: Any?, property: KProperty<*>): String = property.name
}

private class Holder {
    val label by Named()
}

fun describe(): String = Holder().label

// MODULE: main(lib)
fun box(): String {
    val described = describe()
    return if (described == "label") "OK" else "FAIL $described"
}
