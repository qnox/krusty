import kotlin.reflect.KProperty

class StoredDelegate(val value: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = value
}

operator fun ByExtension.getValue(thisRef: Any?, property: KProperty<*>): String = label

operator fun Unit.getValue(thisRef: Any?, property: KProperty<*>): String = "U"

class ByThis {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String =
        if (thisRef === this) "T" else "bad"

    val s: String by this
}

class ByExtension(val label: String) {
    val s: String by this
}

class ByUnit {
    val s: String by Unit
}

class Outer(val tag: String) {
    val stored = StoredDelegate(tag)

    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = tag

    inner class Mid {
        val byOuter: String by this@Outer
        val byOuterProp: String by stored

        inner class Deep {
            val byOuterDeep: String by this@Outer
            val byOuterPropDeep: String by stored
        }
    }

    fun localClassAndObject(d: StoredDelegate): String {
        class Local {
            fun readOuter(): String = this@Outer.tag
            val byOuter: String by this@Outer
            val byCaptured: String by d
        }
        val obj = object {
            fun readOuter(): String = this@Outer.tag
            val byOuter: String by this@Outer
            val byCaptured: String by d
        }
        val local = Local()
        return local.readOuter() + local.byOuter + local.byCaptured +
            obj.readOuter() + obj.byOuter + obj.byCaptured
    }
}

fun box(): String {
    if (ByThis().s != "T") return "fail byThis"
    if (ByExtension("E").s != "E") return "fail byExtension"
    if (ByUnit().s != "U") return "fail byUnit"
    val outer = Outer("O")
    val mid = outer.Mid()
    val deep = mid.Deep()
    if (mid.byOuter != "O" || mid.byOuterProp != "O") return "fail mid"
    if (deep.byOuterDeep != "O" || deep.byOuterPropDeep != "O") return "fail deep"
    if (outer.localClassAndObject(StoredDelegate("D")) != "OODOOD") return "fail local"
    return "OK"
}
