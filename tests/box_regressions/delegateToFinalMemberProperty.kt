// WITH_STDLIB
import kotlin.reflect.KProperty

class Store(var value: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = value + property.name
    operator fun setValue(thisRef: Any?, property: KProperty<*>, v: String) {
        value = v
    }
}

class Box

open class Base {
    val inherited = Store("i")
    open val opened = Store("o")
}

object Shared {
    val store = Store("s")
}

class Other {
    val store = Store("t")
}

// A delegate that reads a final member `val` with a default getter, on `this`, on another final
// `val`, or on an object, is read again at each use: no `$delegate` field is stored.
class Host(param: Store) : Base() {
    private val store = Store("a")
    val exposed = Store("e")
    private val other = Other()
    var plain: String by store
    val viaExposed: String by exposed
    val viaChain: String by other.store
    val viaObject: String by Shared.store

    // These keep their delegate in a field: a constructor parameter, a property inherited through
    // a fake override, an open property, a `var` and a computed property.
    var mutable = Store("m")
    val computed: Store get() = Store("c")
    val viaParam: String by param
    val viaInherited: String by inherited
    val viaOpened: String by opened
    val viaMutable: String by mutable
    val viaComputed: String by computed

    fun run(box: Box): String {
        val label = "xlabel"
        plain = "y"
        mutable = Store("n")
        return label + plain + viaExposed + viaChain + viaObject + viaParam + viaInherited +
            viaOpened + viaMutable + viaComputed
    }
}

class WithCompanion {
    companion object {
        private val store = Store("k")
        val inCompanion: String by store
    }
}

fun box(): String {
    val result = Host(Store("p")).run(Box()) + WithCompanion.inCompanion
    val expected = "xlabelyplaineviaExposedtviaChainsviaObjectpviaParamiviaInherited" +
        "oviaOpenedmviaMutablecviaComputedkinCompanion"
    return if (result == expected) "OK" else result
}
