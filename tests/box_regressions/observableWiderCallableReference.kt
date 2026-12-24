// Delegates.observable widens an invariant T inferred from the initial value up to the property
// type. A callable reference adapted to that narrower T still offers its declared function type,
// so a listener whose parameters are supertypes of the widened T is the one that runs.
import kotlin.properties.Delegates
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty

open class Base
class Child : Base()

val log = StringBuilder()

fun fire(property: KProperty<*>, oldValue: Any?, newValue: Any?) {
    log.append(property.name)
    log.append(':')
    log.append(render(oldValue))
    log.append("->")
    log.append(render(newValue))
    log.append(';')
}

fun render(value: Any?): String = when (value) {
    null -> "null"
    is Child -> "Child"
    is Base -> "Base"
    else -> value.toString()
}

class Holder {
    var text: String? by Delegates.observable("", ::fire)
    var missing: String? by Delegates.observable(null, ::fire)
    var count: Int? by Delegates.observable(0, ::fire)
    var exact: String by Delegates.observable("", ::fire)
    var wider: Base by Delegates.observable(Child(), ::fire)

    fun stored(seed: String): ReadWriteProperty<Any?, String?> =
        Delegates.observable(seed, ::fire)
}

fun box(): String {
    val holder = Holder()
    holder.text = "next"
    holder.text = null
    holder.missing = "present"
    holder.count = null
    holder.exact = "other"
    holder.wider = Base()
    var stored by holder.stored("seed")
    stored = "grown"
    val expected =
        "text:->next;text:next->null;missing:null->present;count:0->null;exact:->other;wider:Child->Base;stored:seed->grown;"
    return if (log.toString() == expected) "OK" else log.toString()
}
