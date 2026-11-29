// KOTLINC_VERSION: [2.4.20,)
// LANGUAGE: +CompanionBlocks
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty

class Store(var value: String) : ReadWriteProperty<Any?, String> {
    override fun getValue(thisRef: Any?, property: KProperty<*>) = value
    override fun setValue(thisRef: Any?, property: KProperty<*>, v: String) { value = v }
}

class C {
    companion {
        var a: String by Store("O")
    }
}

class D {
    companion {
        var a: String by Store("K")
    }
}

fun box(): String {
    val r = C.a + D.a
    return if (r == "OK") "OK" else r
}
