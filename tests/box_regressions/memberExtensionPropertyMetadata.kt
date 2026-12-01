// WITH_REFLECT
// A member extension property's delegate is handed its metadata: an unbound KProperty2, which is
// neither a KProperty0 nor a KProperty1, and whose `get` and `set` take the class instance first
// and then the extension receiver.

import kotlin.reflect.KMutableProperty1
import kotlin.reflect.KMutableProperty2
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty0
import kotlin.reflect.KProperty1
import kotlin.reflect.KProperty2

class Box(var text: String)

var seen: KProperty<*>? = null

class Store {
    private val values = HashMap<String, String>()

    operator fun getValue(thisRef: Box, property: KProperty<*>): String {
        seen = property
        return values[thisRef.text + "." + property.name] ?: "${thisRef.text}-unset"
    }

    operator fun setValue(thisRef: Box, property: KProperty<*>, value: String) {
        seen = property
        values[thisRef.text + "." + property.name] = value
    }
}

class Host {
    private val store = Store()

    var Box.label: String by store

    var Box.mirrored: String by Box::text

    fun write(box: Box, value: String) {
        box.label = value
    }

    fun read(box: Box): String = box.label

    fun mirror(box: Box, value: String): String {
        box.mirrored = value
        return box.mirrored
    }
}

fun box(): String {
    val host = Host()
    val box = Box("b")
    if (host.read(box) != "b-unset") return "fail unset: ${host.read(box)}"
    host.write(box, "first")
    val property = seen ?: return "fail no metadata"
    if (property.name != "label") return "fail name: ${property.name}"
    if (property is KProperty0<*>) return "fail KProperty0"
    if (property is KProperty1<*, *>) return "fail KProperty1"
    if (property is KMutableProperty1<*, *>) return "fail KMutableProperty1"

    host.write(box, "second")
    if (host.read(box) != "second") return "fail second write: ${host.read(box)}"
    if (seen != property) return "fail metadata identity"

    val read = property as? KProperty2<Host, Box, String> ?: return "fail not KProperty2"
    if (read.get(host, box) != "second") return "fail get: ${read.get(host, box)}"
    val write = property as? KMutableProperty2<Host, Box, String> ?: return "fail not mutable"
    write.set(host, box, "third")
    if (host.read(box) != "third") return "fail set: ${host.read(box)}"

    if (host.mirror(box, "OK") != "OK") return "fail mirrored: ${box.text}"
    return box.text
}
