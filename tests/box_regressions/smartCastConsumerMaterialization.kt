interface Marker
interface Mid : Marker
class Concrete(val label: String) : Mid

open class Base(open val tag: String)
open class Middle(tag: String) : Base(tag)
class Leaf(tag: String) : Middle(tag)

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxedId(val raw: Int) : Mid {
    fun render(): String = "V($raw)"
}

fun safeCastValueClass(x: Any?): BoxedId? {
    if (x !is BoxedId) return null
    return x as? BoxedId
}

fun returnBoxedAsAny(x: Any): Any {
    if (x is BoxedId) return x
    return ""
}

fun returnBoxedAsSuper(x: Any): Mid? {
    if (x is BoxedId) return x
    return null
}

fun localBoxedAsAny(x: Any): Any {
    if (x is BoxedId) {
        val copy: Any = x
        return copy
    }
    return ""
}

fun localBoxedAsSuper(x: Any): Mid? {
    if (x is BoxedId) {
        val copy: Mid = x
        return copy
    }
    return null
}

fun assignBoxedAsAny(x: Any): Any {
    var slot: Any = ""
    if (x is BoxedId) slot = x
    return slot
}

fun returnWidenedClass(x: Middle): Base {
    if (x is Leaf) return x
    return x
}

fun localWidenedClass(x: Marker): Any {
    if (x is Concrete) {
        var cur: Marker = x
        cur = Concrete(x.label)
        return cur
    }
    return x
}

fun assignMidSuper(x: Marker): Mid? {
    var slot: Mid? = null
    if (x is Concrete) slot = x
    return slot
}

class Holder {
    var anyField: Any = ""
    var midField: Mid? = null

    fun writeValueAsAny(x: Any) {
        if (x is BoxedId) anyField = x
    }

    fun writeValueAsMid(x: Marker) {
        if (x is Concrete) midField = x
    }
}

var topAny: Any = ""

fun writeTopLevel(x: Any) {
    if (x is BoxedId) topAny = x
}

inline fun <reified T> reifiedReturn(x: Any): T? {
    if (x is T) return x
    return null
}

inline fun <reified T> reifiedLocal(x: Any): Any? {
    if (x is T) {
        val y: Any = x
        return y
    }
    return null
}

fun ifBoxedAsAny(x: Any): Any = if (x is BoxedId) x else 0

fun ifBoxedAsSuper(x: Any): Mid = if (x is BoxedId) x else Concrete("c")

fun box(): String {
    val v = BoxedId(42)
    if (safeCastValueClass(v) != v || safeCastValueClass("no") != null) return "Fail 1"
    if (returnBoxedAsAny(v) != v || returnBoxedAsSuper(v) != v) return "Fail 2"
    if (localBoxedAsAny(v) != v || localBoxedAsSuper(v) != v) return "Fail 3"
    if (assignBoxedAsAny(v) != v) return "Fail 4"
    val leaf = Leaf("L")
    if (returnWidenedClass(leaf).tag != "L") return "Fail 5"
    val concrete = Concrete("C")
    if ((localWidenedClass(concrete) as Concrete).label != "C") return "Fail 6"
    if ((assignMidSuper(concrete) as Concrete).label != "C") return "Fail 7"
    val holder = Holder()
    holder.writeValueAsAny(v)
    holder.writeValueAsMid(concrete)
    writeTopLevel(v)
    if (holder.anyField != v || (holder.midField as Concrete).label != "C" || topAny != v) return "Fail 8"
    if (reifiedReturn<String>("ok") != "ok" || reifiedLocal<String>("ok") != "ok") return "Fail 9"
    if (ifBoxedAsAny(v) != v || ifBoxedAsAny("no") != 0) return "Fail 10"
    if (ifBoxedAsSuper(v) != v || (ifBoxedAsSuper("no") as Concrete).label != "c") return "Fail 11"
    return "OK"
}
