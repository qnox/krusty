import kotlin.reflect.KProperty

class UnitDelegate {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Unit = Unit
    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: Unit) {}
}

val topBacking: Unit = Unit
var topBackingVar: Unit = Unit
val topCustom: Unit
    get() = Unit
var topCustomVar: Unit
    get() = Unit
    set(value) {}
val topDelegated: Unit by UnitDelegate()
var topDelegatedVar: Unit by UnitDelegate()
val Int.extUnit: Unit
    get() = Unit

class UnitHolder(var value: Unit) {
    val prop: Unit = Unit
}

fun box(): String {
    topBackingVar = topBacking
    topCustomVar = topCustom
    topDelegatedVar = topDelegated
    val ext = 1.extUnit
    val holder = UnitHolder(ext)
    holder.value = holder.prop
    return "OK"
}
