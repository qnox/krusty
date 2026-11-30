// WITH_REFLECT
// A delegated property of a generic class is handed the reference a source `::p` makes, at the
// class applied to its own type parameters: `get` and `set` reach the property through an `A<T>`
// receiver, a private setter included, and a generic host's member extension property is a
// `KMutableProperty2` taking the host and then the extension receiver.

import kotlin.reflect.KMutableProperty1
import kotlin.reflect.KMutableProperty2
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty1

var last: KProperty<*>? = null

class Recorder<V>(private var value: V) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): V {
        last = property
        return value
    }

    operator fun setValue(thisRef: Any?, property: KProperty<*>, newValue: V) {
        last = property
        value = newValue
    }
}

open class A<T>(initial: T) {
    var item: T by Recorder(initial)

    var guarded: T by Recorder(initial)
        private set

    fun replaceGuarded(value: T) {
        guarded = value
    }
}

class Box(val text: String)

class Host<T>(val marker: T) {
    var Box.tagged: String by Recorder("unset")

    fun write(box: Box, value: String) {
        box.tagged = value
    }

    fun read(box: Box): String = box.tagged
}

fun box(): String {
    val a = A("a")
    a.item = "b"
    val item = last as? KMutableProperty1<A<String>, String> ?: return "fail item: $last"
    if (item.name != "item") return "fail item name: ${item.name}"
    if (item.get(a) != "b") return "fail item get: ${item.get(a)}"
    item.set(a, "c")
    if (a.item != "c") return "fail item set: ${a.item}"

    a.replaceGuarded("d")
    val guarded = last as? KProperty1<A<String>, String> ?: return "fail guarded: $last"
    if (guarded.name != "guarded") return "fail guarded name: ${guarded.name}"
    if (guarded.get(a) != "d") return "fail guarded get: ${guarded.get(a)}"

    val host = Host(1)
    val box = Box("x")
    host.write(box, "e")
    val tagged = last as? KMutableProperty2<Host<Int>, Box, String> ?: return "fail tagged: $last"
    if (tagged.name != "tagged") return "fail tagged name: ${tagged.name}"
    if (tagged.get(host, box) != "e") return "fail tagged get: ${tagged.get(host, box)}"
    tagged.set(host, box, "OK")
    return host.read(box)
}
